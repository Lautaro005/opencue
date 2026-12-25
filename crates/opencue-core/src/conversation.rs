//! What a model is given of a conversation.
//!
//! A model reads a request from its start, and whatever starts like the previous one doesn't have
//! to be read again: a local server keeps it in its cache, and the ones in the cloud charge a
//! fraction for it. So a request goes from what never changes to what always does: the prompt and
//! the tools, what the agent knew when the conversation started (its profile and memory), the
//! summary of the oldest messages, the messages, and in the end what is news. The start only
//! moves when a summary takes the place of the older part of the conversation.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::context::{self, Budget};
use crate::files::FileView;
use crate::models::*;
use crate::providers::{ChatMessage, ChatRequest, LlmProvider, ToolSpec};
use crate::Core;

/// The most messages that are read of a conversation.
pub(crate) const HISTORY_LIMIT: i64 = 400;
/// Past this many messages the older ones are summarized, however short they are.
const MANY: usize = 200;
/// News for the agent longer than this (in characters) go to the start of the conversation.
const NEWS: usize = 2_000;
/// How long to wait before asking again for a summary that failed.
const RETRY: Duration = Duration::from_secs(120);
/// Answers in a row that can put off the update of the memory.
pub(crate) const PUT_OFF: usize = 6;

const SUMMARY: &str = "Write a structured summary: the user's goals and what exactly they asked for, decisions made, facts and preferences learned, \
     work done (with file paths, names and URLs), what failed, and what is still open or comes next. \
     Keep what still matters of any earlier summary. Short bullet points, under 500 words, no preamble.";

/// What identifies the conversation an agent has in a chat: in a group each one has its own.
pub(crate) fn conversation_key(thread_id: &str, agent_id: &str) -> String {
    if thread_id == agent_id {
        thread_id.to_string()
    } else {
        format!("{thread_id}:{agent_id}")
    }
}

/// The older part of a conversation, in short.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Summary {
    /// The messages up to this moment are only in the text.
    pub upto: String,
    pub text: String,
    /// The tool results up to this moment are sent shortened.
    pub short: String,
}

/// What an agent knows besides the conversation: its profile and its memory.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Known {
    day: String,
    pub instructions: String,
    pub soul: String,
    memory: Vec<String>,
    shared: Vec<String>,
}

fn listed(name: &str, entries: &[String], from: usize) -> String {
    entries
        .iter()
        .enumerate()
        .skip(from)
        .map(|(i, e)| format!("- [{name}#{}] {e}\n", i + 1))
        .collect()
}

impl Known {
    /// The end of the instructions a conversation starts with.
    fn prompt(&self) -> String {
        let mut s = String::new();
        if !self.memory.is_empty() {
            s.push_str(&format!(
                "\n\n## What you remember (your memory)\n{}",
                listed("", &self.memory, 0)
            ));
        }
        if !self.shared.is_empty() {
            s.push_str(&format!(
                "\n\n## Shared memory (known to all agents)\n{}",
                listed("global ", &self.shared, 0)
            ));
        }
        s
    }

    /// What changed since, to be told at the end of the conversation.
    fn news(&self, now: &Known) -> String {
        let mut parts = vec![];
        for (what, old, new) in [
            ("instructions", &self.instructions, &now.instructions),
            ("soul", &self.soul, &now.soul),
        ] {
            if old != new {
                parts.push(format!(
                    "Your {what} changed. They are now, instead of the ones above:\n{}",
                    if new.is_empty() { "(empty)" } else { new }
                ));
            }
        }
        for (what, name, old, new) in [
            ("your memory", "", &self.memory, &now.memory),
            ("the shared memory", "global ", &self.shared, &now.shared),
        ] {
            if old == new {
                continue;
            }
            parts.push(if new.starts_with(old) {
                format!("New in {what}:\n{}", listed(name, new, old.len()))
            } else if new.is_empty() {
                format!("There is nothing left in {what}.")
            } else {
                // The numbers moved, so the whole list is needed.
                format!(
                    "This is {what} now, instead of the list above:\n{}",
                    listed(name, new, 0)
                )
            });
        }
        parts.join("\n\n").trim_end().to_string()
    }
}

/// The notes that go after the last message.
pub(crate) fn notes(news: &str, plan: &str, hint: Option<&str>) -> String {
    let mut parts = vec![];
    if !news.is_empty() {
        parts.push(news.to_string());
    }
    if !plan.trim().is_empty() {
        parts.push(format!(
            "Your current plan (update it with `update_plan`; clear it when done):\n{}",
            plan.trim()
        ));
    }
    parts.extend(hint.map(str::to_string));
    if parts.is_empty() {
        return String::new();
    }
    format!(
        "<opencue_notes>\nFrom OpenCue, not from the user: how things stand now. Take it into account without mentioning it.\n\n{}\n</opencue_notes>",
        parts.join("\n\n")
    )
}

/// An agent at work in a chat: what all its requests have in common.
#[derive(Clone)]
pub(crate) struct Talk {
    pub thread_id: String,
    pub agent: Agent,
    pub provider: Arc<dyn LlmProvider>,
    pub provider_id: String,
    pub model: String,
    pub budget: Budget,
    /// The model runs on this computer.
    pub local: bool,
    pub shared_memory: bool,
    pub tools: Vec<ToolSpec>,
    pub supports_tools: bool,
    pub view: FileView,
    /// The instructions, up to what the agent knows.
    pub base: String,
    /// The messages that started this run.
    pub pinned: Vec<Message>,
    pub in_plan: bool,
}

/// A request about to be made.
pub(crate) struct Prompt {
    pub system: String,
    pub messages: Vec<ChatMessage>,
    pub news: String,
    summary: Summary,
    /// How long the conversation can get, in tokens.
    limit: usize,
}

impl Prompt {
    fn size(&self) -> usize {
        context::conversation_tokens(&self.messages)
    }

    /// Whether the conversation takes more than `percent` of its room.
    pub fn over(&self, percent: usize) -> bool {
        self.size() > self.limit * percent / 100 || self.messages.len() > MANY * percent / 100
    }
}

impl Talk {
    fn key(&self) -> String {
        conversation_key(&self.thread_id, &self.agent.id)
    }

    /// About how many tokens a message takes, with the tool results up to `short` shortened.
    fn weight(&self, m: &Message, short: &str) -> usize {
        let mine = m.agent_id.as_deref() == Some(self.agent.id.as_str());
        let pictures = m.attachments.iter().filter(|a| a.is_image()).count() * 1_000;
        if m.role == Role::Tool {
            return if !mine || !self.supports_tools {
                0
            } else if m.created_at.as_str() <= short {
                context::tokens(&context::shorten(&m.content))
            } else {
                context::tokens(&m.content) + pictures
            };
        }
        let files: usize = m
            .attachments
            .iter()
            .filter(|a| !a.is_image())
            .map(|a| (a.size as usize).min(self.view.inline) / 3)
            .sum();
        let calls: usize = m
            .tool_calls
            .iter()
            .flatten()
            .filter(|_| mine && self.supports_tools)
            .map(|c| context::tokens(&c.arguments.to_string()))
            .sum();
        context::tokens(&crate::providers::strip_think(&m.content)) + pictures + files + calls
    }

    /// A request that goes on with the conversation, so that what was already read of it counts.
    pub fn go_on(&self, system: &str, mut messages: Vec<ChatMessage>, ask: String) -> ChatRequest {
        messages.push(ChatMessage::user(ask));
        ChatRequest {
            model: self.model.clone(),
            system: system.to_string(),
            messages,
            tools: self.tools.clone(),
            temperature: self.agent.settings.temperature,
            cache: Some(self.key()),
            ..Default::default()
        }
    }
}

/// Where to cut a conversation so that the newest messages stay as they are: up to `keep` of them
/// or `room` tokens, and two at least. A tool call always stays with its results, and messages of
/// the same instant stay together (a summary covers up to a moment).
fn cut_at(msgs: &[Message], weight: impl Fn(&Message) -> usize, room: usize, keep: usize) -> usize {
    let mut cut = msgs.len();
    let mut used = 0;
    while cut > 0 {
        let kept = msgs.len() - cut;
        used += weight(&msgs[cut - 1]);
        if kept >= 2 && (used > room || kept >= keep) {
            break;
        }
        cut -= 1;
    }
    loop {
        let caller = msgs[cut..]
            .iter()
            .filter(|m| m.role == Role::Tool)
            .filter_map(|m| m.tool_call_id.as_ref())
            .filter_map(|id| {
                msgs[..cut]
                    .iter()
                    .position(|m| m.tool_calls.iter().flatten().any(|c| &c.id == id))
            })
            .min();
        if let Some(at) = caller {
            cut = at;
        } else if cut > 0 && cut < msgs.len() && msgs[cut - 1].created_at == msgs[cut].created_at {
            cut -= 1;
        } else {
            return cut;
        }
    }
}

impl Core {
    pub(crate) async fn summary(&self, thread_id: &str, agent_id: &str) -> Summary {
        self.store
            .setting(&format!(
                "summary:{}",
                conversation_key(thread_id, agent_id)
            ))
            .await
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    async fn save_summary(&self, key: &str, s: &Summary) -> anyhow::Result<()> {
        self.store
            .set_setting(&format!("summary:{key}"), &serde_json::to_string(s)?)
            .await
    }

    /// Forget the summaries of a chat and what its agents were told in it.
    pub(crate) async fn forget_conversation(&self, thread_id: &str) {
        let of_thread = |k: &str| {
            k == thread_id
                || k.strip_prefix(thread_id)
                    .is_some_and(|r| r.starts_with(':'))
        };
        let _ = self
            .store
            .delete_settings(&format!("summary:{thread_id}"))
            .await;
        self.frozen.lock().unwrap().retain(|k, _| !of_thread(k));
        self.summary_failed
            .lock()
            .unwrap()
            .retain(|k, _| !of_thread(k));
        self.after_answer.lock().unwrap().retain(|k, (token, _)| {
            let gone = of_thread(k);
            if gone {
                token.cancel();
            }
            !gone
        });
    }

    /// The messages after a moment are gone: a summary that covers some of them is no good.
    pub(crate) async fn rewind(&self, thread_id: &str, to: &str) {
        let key = format!("summary:{thread_id}");
        let under = format!("{key}:");
        let stale = self
            .store
            .all_settings()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|(k, _)| *k == key || k.starts_with(&under))
            .filter_map(|(_, raw)| serde_json::from_str::<Summary>(&raw).ok())
            .any(|s| s.upto.as_str() >= to);
        if stale {
            self.forget_conversation(thread_id).await;
        }
    }

    fn knows_now(&self, agent_id: &str, shared: bool) -> Known {
        let texts =
            |f: crate::memory::MemoryFile| f.entries().into_iter().map(|e| e.text).collect();
        Known {
            day: chrono::Local::now().format("%A, %B %-d, %Y").to_string(),
            instructions: self.store.instructions(agent_id).trim().to_string(),
            soul: self.store.soul(agent_id).trim().to_string(),
            memory: texts(self.store.agent_memory(agent_id)),
            shared: if shared {
                texts(self.store.global_memory())
            } else {
                vec![]
            },
        }
    }

    /// What the agent knew when the conversation started, and what changed since. It is told anew
    /// when the day changes, when it gets its first profile and when the news get long.
    pub(crate) fn known(&self, thread_id: &str, agent_id: &str, shared: bool) -> (Known, String) {
        let now = self.knows_now(agent_id, shared);
        let mut all = self.frozen.lock().unwrap();
        let then = all
            .entry(conversation_key(thread_id, agent_id))
            .or_insert_with(|| now.clone());
        let news = then.news(&now);
        let first_profile = then.instructions.is_empty() && then.soul.is_empty();
        let profile = (&then.instructions, &then.soul) != (&now.instructions, &now.soul);
        if then.day != now.day || (first_profile && profile) || news.chars().count() > NEWS {
            *then = now.clone();
            return (now, String::new());
        }
        (then.clone(), news)
    }

    /// The conversation so far, as the model gets it.
    pub(crate) async fn prompt(&self, talk: &Talk) -> anyhow::Result<Prompt> {
        let (known, news) = self.known(&talk.thread_id, &talk.agent.id, talk.shared_memory);
        let summary = self.summary(&talk.thread_id, &talk.agent.id).await;
        let mut system = talk.base.clone();
        system.push_str(&known.prompt());
        if !summary.text.is_empty() {
            system.push_str(&format!(
                "\n\n## Earlier in this conversation (summary)\n{}",
                summary.text
            ));
        }
        system.push_str(&format!("\n\nToday is {}.", known.day));
        let messages = self.history(talk, &summary, None).await?;
        let fixed = context::request_tokens(&system, &[], &talk.tools);
        Ok(Prompt {
            limit: talk.budget.conversation(fixed),
            system,
            messages,
            news,
            summary,
        })
    }

    /// The messages of a chat that the summary doesn't cover.
    pub(crate) async fn since(
        &self,
        thread_id: &str,
        summary: &Summary,
    ) -> anyhow::Result<Vec<Message>> {
        let mut msgs = self.store.messages(thread_id, HISTORY_LIMIT).await?;
        msgs.retain(|m| m.status != "queued" && m.created_at > summary.upto);
        Ok(msgs)
    }

    /// Make room in a conversation that got long: first the old tool results are shortened, and
    /// if that is not enough the older part is summarized. The newest messages stay as they are.
    /// Says whether anything changed.
    pub(crate) async fn compact(&self, talk: &Talk, prompt: &Prompt) -> anyhow::Result<bool> {
        let key = talk.key();
        let limit = prompt.limit;
        let mut next = prompt.summary.clone();
        let msgs = self.since(&talk.thread_id, &next).await?;
        let size = |list: &[Message], short: &str| {
            list.iter().map(|m| talk.weight(m, short)).sum::<usize>()
        };
        let cut = cut_at(
            &msgs,
            |m| talk.weight(m, &prompt.summary.short),
            limit * 30 / 100,
            talk.budget.keep,
        );
        if cut == 0 {
            return Ok(false);
        }
        let upto = msgs[cut - 1].created_at.clone();
        let before = size(&msgs, &next.short);
        let after = size(&msgs, &upto);
        let shortened = after < before * 95 / 100;
        if shortened {
            next.short = upto.clone();
        }
        let enough = after <= limit * 60 / 100 && msgs.len() <= MANY / 2;
        let little = size(&msgs[..cut], &next.short) < limit / 4 && msgs.len() <= MANY;
        let failed = self
            .summary_failed
            .lock()
            .unwrap()
            .get(&key)
            .is_some_and(|at| at.elapsed() < RETRY);
        if (shortened && enough) || cut < 2 || little || failed {
            if shortened {
                self.save_summary(&key, &next).await?;
            }
            return Ok(shortened);
        }
        match self.summarize(talk, prompt, &msgs, cut).await {
            Ok(text) => {
                next.text = text;
                next.upto = upto;
                self.summary_failed.lock().unwrap().remove(&key);
            }
            Err(e) => {
                tracing::warn!("could not summarize a conversation: {e:#}");
                self.summary_failed
                    .lock()
                    .unwrap()
                    .insert(key.clone(), Instant::now());
                // It can't grow forever either.
                if after > limit * 3 {
                    next.text = format!("{}\n(Some older messages were left out.)", next.text)
                        .trim()
                        .to_string();
                    next.upto = upto;
                } else if !shortened {
                    return Ok(false);
                }
            }
        }
        self.save_summary(&key, &next).await?;
        // The start of the conversation is new anyway: what was news goes in it.
        self.frozen.lock().unwrap().remove(&key);
        Ok(true)
    }

    async fn summarize(
        &self,
        talk: &Talk,
        prompt: &Prompt,
        msgs: &[Message],
        cut: usize,
    ) -> anyhow::Result<String> {
        let older = &msgs[..cut];
        // The model has just read all this: going on from there it doesn't have to do it again.
        if talk.supports_tools {
            let messages = self.history(talk, &prompt.summary, Some(cut)).await?;
            if context::conversation_tokens(&messages) <= prompt.limit * 2 {
                let ask = format!(
                    "(OpenCue, not the user: this conversation is getting long, and everything up to here is about to be replaced by a summary of yours, so you can go on without it. \
                     Don't go on with the work, don't answer anything and don't call tools now. {SUMMARY})"
                );
                let req = talk.go_on(&prompt.system, messages, ask);
                let resp = self
                    .chat_fitted(
                        talk.provider.as_ref(),
                        &talk.provider_id,
                        talk.budget.window,
                        req,
                        &|_| {},
                        &|| false,
                    )
                    .await?;
                let text = crate::providers::strip_think(&resp.text).trim().to_string();
                if !text.is_empty() {
                    return Ok(text);
                }
            }
        }
        let names: std::collections::HashMap<String, String> = self
            .store
            .list_agents()
            .await?
            .into_iter()
            .map(|a| (a.id, a.name))
            .collect();
        let mut transcript = String::new();
        if !prompt.summary.text.is_empty() {
            transcript.push_str(&format!("Earlier summary:\n{}\n\n", prompt.summary.text));
        }
        for m in older {
            let who = match m.role {
                Role::User => "User",
                Role::Assistant => m
                    .agent_id
                    .as_ref()
                    .filter(|id| **id != talk.agent.id)
                    .and_then(|id| names.get(id))
                    .map_or("Assistant", String::as_str),
                Role::Tool => "Tool result",
                Role::Event => "Event",
            };
            let text: String = crate::providers::strip_think(&m.content)
                .trim()
                .chars()
                .take(1500)
                .collect();
            if !text.is_empty() {
                transcript.push_str(&format!("{who}: {text}\n"));
            }
        }
        // The summary has to fit too: the most recent part is what matters most.
        let room = talk
            .budget
            .window
            .map_or(70_000, |w| (w * 3 / 2).min(70_000));
        let extra = transcript.chars().count().saturating_sub(room);
        let transcript: String = transcript.chars().skip(extra).collect();
        let req = ChatRequest {
            model: talk.model.clone(),
            system: format!(
                "You compact a conversation for {}, an AI agent, so it can keep going without the old messages. {SUMMARY}",
                talk.agent.name
            ),
            messages: vec![ChatMessage::user(transcript)],
            temperature: Some(0.0),
            ..Default::default()
        };
        let resp = talk.provider.chat(req, &|_| {}).await?;
        let text = crate::providers::strip_think(&resp.text).trim().to_string();
        anyhow::ensure!(!text.is_empty(), "the model answered nothing");
        Ok(text)
    }

    /// The user is waiting for an answer: whatever was being done with the last one can wait.
    /// Says how many answers the memory has yet to go through.
    pub(crate) fn interrupt(&self, thread_id: &str, agent_id: &str) -> usize {
        let map = self.after_answer.lock().unwrap();
        match map.get(&conversation_key(thread_id, agent_id)) {
            Some((token, waiting)) if *waiting < PUT_OFF => {
                token.cancel();
                *waiting
            }
            _ => 0,
        }
    }

    /// Once an agent answered: keep its memory and profile up to date, and make room in the
    /// conversation before the next message needs it.
    pub(crate) fn tidy_up(
        self: &Arc<Self>,
        talk: Talk,
        exchange: Option<crate::runtime::Exchange>,
        waiting: usize,
    ) {
        let key = talk.key();
        let token = CancellationToken::new();
        let waiting = waiting + usize::from(exchange.is_some());
        self.after_answer
            .lock()
            .unwrap()
            .insert(key.clone(), (token.clone(), waiting));
        let core = self.clone();
        tokio::spawn(async move {
            if let Some(ex) = exchange {
                if let Err(e) = core.reflect(&talk, &ex, waiting, &token).await {
                    tracing::debug!("memory/profile update failed: {e:#}");
                }
            }
            if token.is_cancelled() {
                return;
            }
            if let Some((_, n)) = core.after_answer.lock().unwrap().get_mut(&key) {
                *n = 0;
            }
            let room = async {
                let p = core.prompt(&talk).await?;
                if p.over(80) {
                    core.compact(&talk, &p).await?;
                }
                anyhow::Ok(())
            };
            tokio::select! {
                r = room => if let Err(e) = r {
                    tracing::debug!("compaction skipped: {e:#}");
                },
                _ = token.cancelled() => return,
            }
            core.after_answer.lock().unwrap().remove(&key);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(memory: &[&str]) -> Known {
        Known {
            memory: memory.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn news_say_only_what_changed() {
        let old = known(&["a", "b"]);
        assert_eq!(old.news(&old), "");
        assert_eq!(
            old.news(&known(&["a", "b", "c"])),
            "New in your memory:\n- [#3] c"
        );
        // Without the first one the numbers move: the whole list goes.
        let moved = old.news(&known(&["b", "c"]));
        assert!(moved.contains("instead of the list above"), "{moved}");
        assert!(
            moved.contains("[#1] b") && moved.contains("[#2] c"),
            "{moved}"
        );
        assert!(old.news(&known(&[])).contains("nothing left"));
        assert_eq!(notes("", " ", None), "");
        assert!(notes("x", "- [ ] y", Some("z")).ends_with("</opencue_notes>"));
    }

    #[test]
    fn a_cut_never_splits_a_call_from_its_results() {
        let at = |i: usize, role, calls: &[&str], id: Option<&str>| {
            let mut m = crate::runtime::message("t", role, Some("a"), "x");
            m.created_at = format!("2026-01-01T00:00:{i:02}.000Z");
            m.tool_calls = (!calls.is_empty()).then(|| {
                calls
                    .iter()
                    .map(|c| ToolCall {
                        id: c.to_string(),
                        name: "t".into(),
                        arguments: serde_json::json!({}),
                    })
                    .collect()
            });
            m.tool_call_id = id.map(str::to_string);
            m
        };
        let mut msgs = vec![
            at(0, Role::User, &[], None),
            at(1, Role::Assistant, &["1"], None),
            at(2, Role::Tool, &[], Some("1")),
            at(3, Role::Assistant, &["2", "3"], None),
            at(4, Role::Tool, &[], Some("2")),
            at(5, Role::Tool, &[], Some("3")),
            at(6, Role::Assistant, &[], None),
        ];
        // Two would be kept, but the result needs its call, and that one its other result.
        assert_eq!(cut_at(&msgs, |_| 10, 5, 14), 3);
        assert_eq!(cut_at(&msgs, |_| 10, 1_000, 3), 3);
        assert_eq!(cut_at(&msgs, |_| 10, 1_000, 14), 0);
        msgs[2].created_at = msgs[3].created_at.clone();
        assert_eq!(cut_at(&msgs, |_| 10, 5, 14), 1);
        assert_eq!(cut_at(&[], |_| 10, 5, 14), 0);
    }

    #[test]
    fn old_summaries_still_load() {
        let s: Summary = serde_json::from_str(r#"{"upto":"x","text":"y"}"#).unwrap();
        assert_eq!(
            (s.upto.as_str(), s.text.as_str(), s.short.as_str()),
            ("x", "y", "")
        );
    }
}
