//! End-to-end with a small local model: what it is sent fits in what its server says it can read, a
//! refusal is learnt from, and the files of the chat can be read without a computer.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use opencue_core::models::{Agent, AgentSettings, Message, NewAgent, NewAttachment, Role};
use opencue_core::paths::Paths;
use opencue_core::providers::{ProviderConfig, ProviderKind};
use opencue_core::Core;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

type Asked = Arc<Mutex<Vec<Value>>>;

/// A llama.cpp-like server: `models` for the questions about the model, and `answer` (given the
/// number of the turn and its body) for the turns, which are kept.
async fn server(
    models: Value,
    answer: impl Fn(usize, &Value) -> (u16, String) + Send + Sync + 'static,
) -> (String, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let asked: Asked = Default::default();
    let log = asked.clone();
    let answer = Arc::new(answer);
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (log, answer, models) = (log.clone(), answer.clone(), models.clone());
            tokio::spawn(async move {
                let mut buf: Vec<u8> = vec![];
                let mut part = vec![0u8; 65536];
                let body = loop {
                    let n = sock.read(&mut part).await.unwrap();
                    buf.extend_from_slice(&part[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let len = head
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        if body.len() >= len || n == 0 {
                            break body.to_string();
                        }
                    }
                };
                let (status, kind, out) = if buf.starts_with(b"GET ") {
                    (200, "application/json", models.to_string())
                } else {
                    let body: Value = serde_json::from_str(&body).unwrap();
                    let n = {
                        let mut log = log.lock().unwrap();
                        log.push(body.clone());
                        log.len() - 1
                    };
                    let (status, out) = answer(n, &body);
                    (status, "text/event-stream", out)
                };
                let msg = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}",
                    out.len()
                );
                sock.write_all(msg.as_bytes()).await.unwrap();
                sock.shutdown().await.ok();
            });
        }
    });
    (base, asked)
}

fn says(text: &str) -> (u16, String) {
    let v = json!({ "choices": [{ "delta": { "content": text } }] });
    (200, format!("data: {v}\n\ndata: [DONE]\n\n"))
}

fn calls(tool: &str, args: Value) -> (u16, String) {
    let v = json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "c1",
        "function": { "name": tool, "arguments": args.to_string() } }] } }] });
    (200, format!("data: {v}\n\ndata: [DONE]\n\n"))
}

async fn agent(core: &Arc<Core>, base: String, settings: AgentSettings) -> Agent {
    let p = core
        .save_provider(
            ProviderConfig {
                id: String::new(),
                kind: ProviderKind::Llamacpp,
                name: "Local".into(),
                base_url: Some(base),
                default_model: Some("small".into()),
                enabled: true,
                has_key: false,
            },
            None,
        )
        .await
        .unwrap();
    core.create_agent(NewAgent {
        name: "Ada".into(),
        provider_id: Some(p.id),
        settings: Some(AgentSettings {
            auto_memory: false,
            auto_profile: false,
            ..settings
        }),
        ..Default::default()
    })
    .await
    .unwrap()
}

/// Wait for the agent to finish; its messages.
async fn finished(core: &Arc<Core>, agent: &Agent) -> Vec<Message> {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let msgs = core.store.messages(&agent.id, 100).await.unwrap();
            let replied = msgs
                .last()
                .is_some_and(|m| m.role == Role::Assistant && m.status != "streaming");
            if replied && !core.is_busy(&agent.id) {
                return msgs;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .expect("the agent replied")
}

/// About how many tokens a request takes (four characters each is on the low side for JSON).
fn size(body: &Value) -> usize {
    body.to_string().chars().count() / 4
}

#[tokio::test]
async fn the_first_message_fits_in_a_small_model() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(Paths::at(dir.path()).unwrap()).await.unwrap();
    // Trained for 128k, but started with 4k: the second one is what counts.
    let models = json!({ "data": [{ "id": "small", "context_length": 4096,
        "meta": { "n_ctx_train": 131072, "n_ctx": 4096 } }] });
    let (base, asked) = server(models, |_, _| says("Hello")).await;
    let ada = agent(&core, base, AgentSettings::default()).await;

    let w = core
        .context_window(ada.provider_id.as_deref().unwrap(), "small", None)
        .await
        .unwrap();
    assert_eq!((w.tokens, w.max), (Some(4096), Some(131072)));

    core.send_message(&ada.id, "Hi").await.unwrap();
    finished(&core, &ada).await;
    let first = size(&asked.lock().unwrap()[0]);
    assert!(first < 3300, "the first request takes about {first} tokens");

    // Nor does it overflow later on, and what was just said is always there.
    for i in 0..8 {
        let long = format!("Message {i}: {}", "some words to fill it ".repeat(120));
        core.send_message(&ada.id, &long).await.unwrap();
        finished(&core, &ada).await;
    }
    for body in asked.lock().unwrap().iter() {
        assert!(size(body) < 4096, "{} tokens", size(body));
    }
    let last = asked.lock().unwrap().last().unwrap().to_string();
    assert!(last.contains("Message 7"), "{last}");
}

#[tokio::test]
async fn a_refusal_for_size_is_learnt_and_asked_again() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(Paths::at(dir.path()).unwrap()).await.unwrap();
    // It doesn't say, and the user wrote more than it takes.
    let models = json!({ "data": [{ "id": "small" }] });
    let (base, asked) = server(models, |n, _| {
        if n == 0 {
            let e = json!({ "error": { "code": 400, "type": "exceed_context_size_error",
                "message": "the request exceeds the available context size, try increasing it",
                "n_prompt_tokens": 9000, "n_ctx": 4096 } });
            (400, e.to_string())
        } else {
            says("Hello")
        }
    })
    .await;
    let ada = agent(
        &core,
        base,
        AgentSettings {
            context_tokens: Some(32_768),
            ..Default::default()
        },
    )
    .await;
    core.send_message(&ada.id, "Hi").await.unwrap();
    let msgs = finished(&core, &ada).await;
    assert_eq!(msgs.last().unwrap().content, "Hello");
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    let (a, b) = (size(&asked[0]), size(&asked[1]));
    assert!(b < 4096 && b < a, "{a} tokens, then {b}");
}

fn file(name: &str, bytes: &[u8]) -> NewAttachment {
    NewAttachment {
        name: name.into(),
        data: base64::engine::general_purpose::STANDARD.encode(bytes),
    }
}

#[tokio::test]
async fn files_are_read_without_a_computer_and_only_in_their_chat() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(Paths::at(dir.path()).unwrap()).await.unwrap();
    let models = json!({ "data": [{ "id": "small", "context_length": 32768 }] });
    let (base, asked) = server(models, |n, _| match n {
        0 => calls(
            "read_attachment",
            json!({ "file": "sales.csv", "find": "row 4999" }),
        ),
        _ => says("Row 4999 sold 9998."),
    })
    .await;
    // The computer is "None", as by default.
    let ada = agent(&core, base, AgentSettings::default()).await;
    let mut csv = String::from("name,sold\n");
    for i in 0..5000 {
        csv.push_str(&format!("row {i},{}\n", i * 2));
    }
    core.send_message_with_files(&ada.id, "How much?", &[file("sales.csv", csv.as_bytes())])
        .await
        .unwrap();
    let msgs = finished(&core, &ada).await;
    let tool = msgs.iter().find(|m| m.role == Role::Tool).unwrap();
    assert!(tool.content.contains("row 4999,9998"), "{}", tool.content);
    let first = asked.lock().unwrap()[0].to_string();
    assert!(first.contains("row 0,0") && first.contains("read_attachment"));

    // The same tool for an agent that runs in a CLI: in this chat it reads, in another it doesn't.
    let args = json!({ "file": "sales.csv" });
    let here = core
        .call_external_tool(&ada.id, Some(&ada.id), "read_attachment", args.clone())
        .await
        .unwrap();
    assert!(here.text.contains("row 0,0"));
    let there = core
        .call_external_tool(&ada.id, Some("another-chat"), "read_attachment", args)
        .await
        .unwrap();
    assert!(!there.text.contains("row 0,0"), "{}", there.text);
}

#[tokio::test]
async fn a_model_that_cannot_see_still_answers() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(Paths::at(dir.path()).unwrap()).await.unwrap();
    let models = json!({ "data": [{ "id": "small", "context_length": 32768 }] });
    let (base, asked) = server(models, |_, body| {
        if body.to_string().contains("image_url") {
            let e = json!({ "error": { "code": 500,
                "message": "image input is not supported - hint: if this is unexpected, you may need to provide the mmproj" } });
            (500, e.to_string())
        } else {
            says("I can't see it")
        }
    })
    .await;
    let ada = agent(&core, base, AgentSettings::default()).await;
    let png = base64::engine::general_purpose::STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==")
        .unwrap();
    core.send_message_with_files(&ada.id, "What is it?", &[file("dot.png", &png)])
        .await
        .unwrap();
    let msgs = finished(&core, &ada).await;
    assert_eq!(msgs.last().unwrap().content, "I can't see it");
    // The next turn doesn't try the picture again.
    core.send_message(&ada.id, "And now?").await.unwrap();
    finished(&core, &ada).await;
    assert_eq!(asked.lock().unwrap().len(), 3);
}
