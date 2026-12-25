//! OpenAI-style `/chat/completions` (OpenAI, xAI, OpenRouter, Ollama, LM Studio, …).

use std::collections::BTreeMap;

use async_trait::async_trait;
use eventsource_stream::Eventsource;
use futures::StreamExt;
use serde_json::{json, Value};

use super::{
    error_for_status, http_client, post_json, ChatRequest, ChatResponse, ChatRole, DeltaSink,
    LlmProvider, ProviderKind,
};
use crate::models::ToolCall;

pub struct OpenAiProvider {
    base_url: String,
    api_key: Option<String>,
    kind: ProviderKind,
    http: reqwest::Client,
}

impl OpenAiProvider {
    pub fn new(base_url: String, api_key: Option<String>, kind: ProviderKind) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key,
            kind,
            http: http_client(),
        }
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut req = self
            .http
            .request(method, format!("{}{}", self.base_url, path));
        if let Some(key) = self.api_key.as_deref().filter(|k| !k.is_empty()) {
            req = req.bearer_auth(key);
        }
        if self.kind == ProviderKind::Openrouter {
            req = req
                .header("HTTP-Referer", "https://github.com/Lautaro005/opencue")
                .header("X-Title", "OpenCue");
        }
        req
    }
}

/// Mistral only accepts tool-call ids of exactly nine letters and digits, so ids made by other
/// providers (or earlier turns) are mapped to a stable nine-character one.
pub(crate) fn mistral_call_id(id: &str) -> String {
    if id.len() == 9 && id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return id.to_string();
    }
    let mut h: u64 = 0xcbf29ce484222325;
    for b in id.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    (0..9)
        .map(|_| {
            let c = ALPHABET[(h % 62) as usize] as char;
            h /= 62;
            c
        })
        .collect()
}

/// Text inside a delta's `content`: a string, or (Mistral's reasoning models) a list of chunks.
fn content_parts(content: &Value) -> (String, String) {
    match content {
        Value::String(s) => (String::new(), s.clone()),
        Value::Array(parts) => {
            let (mut thought, mut text) = (String::new(), String::new());
            for p in parts {
                match p["type"].as_str() {
                    Some("thinking") => {
                        for t in p["thinking"].as_array().into_iter().flatten() {
                            if let Some(s) = t["text"].as_str() {
                                thought.push_str(s);
                            }
                        }
                        if let Some(s) = p["thinking"].as_str() {
                            thought.push_str(s);
                        }
                    }
                    _ => {
                        if let Some(s) = p["text"].as_str() {
                            text.push_str(s);
                        }
                    }
                }
            }
            (thought, text)
        }
        _ => (String::new(), String::new()),
    }
}

pub(crate) fn to_openai_messages_for(req: &ChatRequest, mistral: bool) -> Vec<Value> {
    let call_id = |id: &str| {
        if mistral {
            mistral_call_id(id)
        } else {
            id.to_string()
        }
    };
    let mut out = Vec::with_capacity(req.messages.len() + 1);
    if !req.system.is_empty() {
        out.push(json!({ "role": "system", "content": req.system }));
    }
    // A tool's answer can only be text here: its pictures follow in a message of their own, once
    // every result of the step is in.
    let mut shown: Vec<&super::ImageData> = vec![];
    let picture = |img: &super::ImageData| {
        json!({
            "type": "image_url",
            "image_url": { "url": format!("data:{};base64,{}", img.mime, img.data) }
        })
    };
    let flush = |shown: &mut Vec<&super::ImageData>, out: &mut Vec<Value>| {
        if !shown.is_empty() {
            let mut parts =
                vec![json!({ "type": "text", "text": "[pictures from the tool results above]" })];
            parts.extend(shown.drain(..).map(picture));
            out.push(json!({ "role": "user", "content": parts }));
        }
    };
    let messages = req.tailed();
    for m in messages.iter() {
        if m.role != ChatRole::Tool {
            flush(&mut shown, &mut out);
        }
        match m.role {
            ChatRole::User if !m.images.is_empty() => {
                let mut parts = vec![json!({ "type": "text", "text": m.content })];
                parts.extend(m.images.iter().map(picture));
                out.push(json!({ "role": "user", "content": parts }));
            }
            ChatRole::User => out.push(json!({ "role": "user", "content": m.content })),
            ChatRole::Assistant => {
                let mut msg = json!({ "role": "assistant", "content": m.content });
                if !m.tool_calls.is_empty() {
                    msg["tool_calls"] = m
                        .tool_calls
                        .iter()
                        .map(|c| {
                            json!({
                                "id": call_id(&c.id),
                                "type": "function",
                                "function": { "name": c.name, "arguments": c.arguments.to_string() }
                            })
                        })
                        .collect();
                }
                out.push(msg);
            }
            ChatRole::Tool => {
                out.push(json!({
                    "role": "tool",
                    "tool_call_id": call_id(m.tool_call_id.as_deref().unwrap_or_default()),
                    "content": m.content,
                }));
                shown.extend(&m.images);
            }
        }
    }
    flush(&mut shown, &mut out);
    out
}

/// OpenRouter hands Claude's prompt cache on, but the parts to keep have to be marked: the
/// instructions and the conversation, without the tail.
fn mark_for_claude(messages: &mut [Value], tail: &str) {
    let marked = |text: &str| json!({ "type": "text", "text": text, "cache_control": { "type": "ephemeral" } });
    if let Some(m) = messages.first_mut().filter(|m| m["role"] == "system") {
        m["content"] = json!([marked(m["content"].as_str().unwrap_or_default())]);
    }
    let Some(m) = messages.last_mut().filter(|m| m["role"] != "system") else {
        return;
    };
    let Some(text) = m["content"].as_str().map(str::to_string) else {
        return;
    };
    let kept = text.strip_suffix(tail).unwrap_or(&text).trim_end();
    if kept.is_empty() {
        return;
    }
    let mut parts = vec![marked(kept)];
    if !tail.is_empty() {
        parts.push(json!({ "type": "text", "text": tail }));
    }
    m["content"] = json!(parts);
}

#[derive(Default)]
struct PartialCall {
    id: String,
    name: String,
    arguments: String,
}

#[async_trait]
impl LlmProvider for OpenAiProvider {
    async fn chat(
        &self,
        req: ChatRequest,
        on_delta: DeltaSink<'_>,
    ) -> anyhow::Result<ChatResponse> {
        let mistral = self.kind == ProviderKind::MistralApi;
        let mut body = json!({
            "model": req.model,
            "messages": to_openai_messages_for(&req, mistral),
            "stream": true,
        });
        if let Some(id) = &req.cache {
            // Requests of one conversation should reach the machine that has it in its cache.
            match self.kind {
                ProviderKind::Openai | ProviderKind::Xai | ProviderKind::MistralApi => {
                    body["prompt_cache_key"] = json!(id);
                }
                ProviderKind::Openrouter => {
                    body["session_id"] = json!(id);
                    if req.model.contains("anthropic/") {
                        if let Some(m) = body["messages"].as_array_mut() {
                            mark_for_claude(m, &req.tail);
                        }
                    }
                }
                _ => {}
            }
        }
        // Mistral rejects request fields it doesn't know and reports usage on its own.
        if !mistral {
            body["stream_options"] = json!({ "include_usage": true });
        }
        if let Some(t) = req.temperature {
            body["temperature"] = json!(t);
        }
        if !req.tools.is_empty() {
            body["tools"] = req
                .tools
                .iter()
                .map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.parameters } }))
                .collect();
        }

        let resp = post_json(
            &self.base_url,
            || self.request(reqwest::Method::POST, "/chat/completions"),
            body,
        )
        .await?;

        let mut out = ChatResponse::default();
        let mut calls: BTreeMap<u64, PartialCall> = BTreeMap::new();
        let mut think = super::ThinkStream::default();
        let mut watch = super::ToolWatch::default();
        let req_on_tool = req.on_tool.clone();
        let mut stream = resp.bytes_stream().eventsource();
        while let Some(event) = stream.next().await {
            let event = event?;
            if event.data.trim() == "[DONE]" {
                break;
            }
            let Ok(chunk) = serde_json::from_str::<Value>(&event.data) else {
                continue;
            };
            if let Some(err) = chunk.get("error") {
                anyhow::bail!(
                    "provider error: {}",
                    err.get("message")
                        .and_then(Value::as_str)
                        .unwrap_or(&err.to_string())
                );
            }
            if let Some(usage) = chunk.get("usage").filter(|u| !u.is_null()) {
                out.input_tokens = usage["prompt_tokens"].as_i64().unwrap_or(out.input_tokens);
                out.output_tokens = usage["completion_tokens"]
                    .as_i64()
                    .unwrap_or(out.output_tokens);
                out.cached_tokens = usage["prompt_tokens_details"]["cached_tokens"]
                    .as_i64()
                    .unwrap_or(out.cached_tokens);
            }
            let Some(delta) = chunk.pointer("/choices/0/delta") else {
                continue;
            };
            // Reasoning models stream their thinking apart from the answer.
            if let Some(text) = delta
                .get("reasoning_content")
                .or_else(|| delta.get("reasoning"))
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
            {
                let piece = think.reasoning(text);
                out.text.push_str(&piece);
                on_delta(&piece);
            }
            if let Some(content) = delta.get("content") {
                let (thought, text) = content_parts(content);
                if !thought.is_empty() {
                    let piece = think.reasoning(&thought);
                    out.text.push_str(&piece);
                    on_delta(&piece);
                }
                if !text.is_empty() {
                    let piece = think.answer(&text);
                    out.text.push_str(&piece);
                    on_delta(&piece);
                }
            }
            if let Some(tool_calls) = delta.get("tool_calls").and_then(Value::as_array) {
                for (pos, tc) in tool_calls.iter().enumerate() {
                    let index = tc
                        .get("index")
                        .and_then(Value::as_u64)
                        .unwrap_or(pos as u64);
                    let entry = calls.entry(index).or_default();
                    if let Some(id) = tc.get("id").and_then(Value::as_str) {
                        entry.id = id.to_string();
                    }
                    let new_name = tc.pointer("/function/name").and_then(Value::as_str);
                    if let Some(name) = new_name {
                        entry.name.push_str(name);
                    }
                    watch.feed(
                        &req_on_tool,
                        index,
                        new_name.unwrap_or(""),
                        tc.pointer("/function/arguments")
                            .and_then(Value::as_str)
                            .unwrap_or(""),
                    );
                    if let Some(args) = tc.pointer("/function/arguments") {
                        match args {
                            Value::String(s) => entry.arguments.push_str(s),
                            // Some servers (Ollama) send the arguments as an object in one go.
                            other => entry.arguments = other.to_string(),
                        }
                    }
                }
            }
        }

        let closing = think.finish();
        if !closing.is_empty() {
            out.text.push_str(&closing);
            on_delta(&closing);
        }
        out.tool_calls = calls
            .into_values()
            .filter(|c| !c.name.is_empty())
            .map(|c| ToolCall {
                id: if c.id.is_empty() {
                    format!("call_{}", crate::db::new_id())
                } else {
                    c.id
                },
                name: c.name,
                arguments: if c.arguments.trim().is_empty() {
                    json!({})
                } else {
                    serde_json::from_str(&c.arguments)
                        .unwrap_or_else(|_| json!({ "_raw": c.arguments }))
                },
            })
            .collect();
        Ok(out)
    }

    async fn list_models(&self) -> anyhow::Result<Vec<String>> {
        let resp = self.request(reqwest::Method::GET, "/models").send().await?;
        let resp = error_for_status(resp).await?;
        let v: Value = resp.json().await?;
        let mut models: Vec<String> = v["data"]
            .as_array()
            .or_else(|| v["models"].as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| {
                        m.get("id")
                            .or_else(|| m.get("name"))
                            .and_then(Value::as_str)
                            .map(|id| id.strip_prefix("models/").unwrap_or(id).to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Groq and Mistral list speech, embedding and moderation models next to the chat ones.
        if matches!(self.kind, ProviderKind::Groq | ProviderKind::MistralApi) {
            const NOT_CHAT: [&str; 8] = [
                "whisper",
                "tts",
                "orpheus",
                "embed",
                "moderation",
                "ocr",
                "guard",
                "transcribe",
            ];
            models.retain(|m| !NOT_CHAT.iter().any(|k| m.to_lowercase().contains(k)));
        }
        if self.kind == ProviderKind::LlamaApp {
            models = crate::llama_app::chat_models(&v);
        }
        models.sort();
        models.dedup();
        Ok(models)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_of_tools_follow_all_the_results_of_a_step() {
        use crate::providers::{ChatMessage, ImageData};
        let mut shot = ChatMessage::tool("a", "Picture");
        shot.images = vec![ImageData {
            mime: "image/png".into(),
            data: "AA".into(),
        }];
        let req = ChatRequest {
            messages: vec![
                ChatMessage::user("look"),
                ChatMessage::assistant("", vec![]),
                shot,
                ChatMessage::tool("b", "text"),
            ],
            ..Default::default()
        };
        let m = to_openai_messages_for(&req, false);
        let roles: Vec<_> = m.iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["user", "assistant", "tool", "tool", "user"]);
        assert_eq!(m[2]["content"], "Picture");
        assert_eq!(
            m[4]["content"][1]["image_url"]["url"],
            "data:image/png;base64,AA"
        );
    }

    #[test]
    fn mistral_ids_are_nine_alphanumerics_and_stable() {
        let a = mistral_call_id("call_0b3f-long-id");
        assert_eq!(a.len(), 9);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric()));
        assert_eq!(a, mistral_call_id("call_0b3f-long-id"));
        assert_eq!(mistral_call_id("abc123XYZ"), "abc123XYZ");
    }

    #[test]
    fn content_chunks_split_reasoning_from_the_answer() {
        let v = json!([{"type":"thinking","thinking":[{"type":"text","text":"hm"}]},{"type":"text","text":"Hi"}]);
        assert_eq!(content_parts(&v), ("hm".to_string(), "Hi".to_string()));
        assert_eq!(content_parts(&json!("yo")).1, "yo");
    }
}
