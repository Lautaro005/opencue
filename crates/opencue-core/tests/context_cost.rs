//! What a conversation costs to read: a mock server keeps every request and works out how much of
//! it a prompt cache could reuse (the part that starts exactly like an earlier request).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use opencue_core::models::{Agent, AgentSettings, ApprovalMode, NewAgent};
use opencue_core::paths::Paths;
use opencue_core::providers::{ProviderConfig, ProviderKind};
use opencue_core::Core;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// What a request is for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Turn,
    Memory,
    Summary,
}

#[derive(Clone)]
struct Seen {
    kind: Kind,
    body: Value,
    /// The request the way a chat template lays it out: tools, instructions, messages.
    text: String,
}

type Log = Arc<Mutex<Vec<Seen>>>;

fn last_text(body: &Value) -> String {
    body["messages"]
        .as_array()
        .and_then(|m| m.last())
        .map(|m| m["content"].as_str().unwrap_or_default().to_string())
        .unwrap_or_default()
}

fn kind_of(body: &Value) -> Kind {
    let system = body["messages"][0]["content"].as_str().unwrap_or_default();
    let last = last_text(body);
    if system.starts_with("You keep an AI agent's long-term")
        || last.contains("Reply with only a JSON object")
    {
        Kind::Memory
    } else if system.starts_with("You compact a conversation")
        || last.contains("Write a structured summary")
    {
        Kind::Summary
    } else {
        Kind::Turn
    }
}

fn render(body: &Value) -> String {
    let mut s = body["tools"].to_string();
    for m in body["messages"].as_array().into_iter().flatten() {
        s.push_str(&m.to_string());
    }
    s
}

fn common(a: &str, b: &str) -> usize {
    a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count()
}

/// Tokens of the requests from `from` on: `(sent, read again)`. A computer's own server keeps the
/// last request it read; a cloud service keeps them all for a while.
fn cost(log: &[Seen], from: usize, only_last: bool) -> (usize, usize) {
    let (mut sent, mut fresh) = (0, 0);
    for i in from..log.len() {
        let old = if only_last { i.saturating_sub(1) } else { 0 };
        let hit = log[old..i]
            .iter()
            .map(|p| common(&p.text, &log[i].text))
            .max()
            .unwrap_or(0);
        sent += log[i].text.len() / 4;
        fresh += (log[i].text.len() - hit) / 4;
    }
    (sent, fresh)
}

async fn serve(
    window: usize,
    answer: impl Fn(Kind, &Value, usize) -> Value + Send + Sync + 'static,
) -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let log: Log = Default::default();
    let seen = log.clone();
    let answer = Arc::new(answer);
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (seen, answer) = (seen.clone(), answer.clone());
            tokio::spawn(async move {
                let mut buf = vec![];
                let mut part = vec![0u8; 65536];
                let body = loop {
                    let k = sock.read(&mut part).await.unwrap_or(0);
                    buf.extend_from_slice(&part[..k]);
                    if let Some(h) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..h]).to_lowercase();
                        let len = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:")?.trim().parse().ok())
                            .unwrap_or(0usize);
                        if buf.len() >= h + 4 + len {
                            break buf[h + 4..h + 4 + len].to_vec();
                        }
                    }
                    if k == 0 {
                        return;
                    }
                };
                let (mime, out) = if buf.starts_with(b"GET ") {
                    let v = json!({"data":[{"id":"mock-1","context_length":window}]});
                    ("application/json", v.to_string())
                } else {
                    let body: Value = serde_json::from_slice(&body).unwrap();
                    let kind = kind_of(&body);
                    let n = {
                        let mut log = seen.lock().unwrap();
                        let n = log.iter().filter(|s| s.kind == kind).count();
                        log.push(Seen {
                            kind,
                            text: render(&body),
                            body: body.clone(),
                        });
                        n
                    };
                    let delta = answer(kind, &body, n);
                    let e = json!({"choices":[{"delta":delta}]});
                    (
                        "text/event-stream",
                        format!("data: {e}\n\ndata: [DONE]\n\n"),
                    )
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}",
                    out.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}/v1"), log)
}

async fn agent(
    core: &Arc<Core>,
    base: String,
    kind: ProviderKind,
    settings: AgentSettings,
) -> Agent {
    let provider = core
        .save_provider(
            ProviderConfig {
                id: String::new(),
                kind,
                name: "Mock".into(),
                base_url: Some(base),
                default_model: Some("mock-1".into()),
                enabled: true,
                has_key: false,
            },
            Some("test-key".into()),
        )
        .await
        .unwrap();
    core.create_agent(NewAgent {
        name: "Ada".into(),
        provider_id: Some(provider.id),
        settings: Some(settings),
        ..Default::default()
    })
    .await
    .unwrap()
}

/// Sends a message and waits for the answer and for what the agent does after it.
async fn say(core: &Arc<Core>, id: &str, log: &Log, text: &str) {
    core.send_message(id, text).await.unwrap();
    let mut quiet = 0;
    let mut n = 0;
    tokio::time::timeout(Duration::from_secs(60), async {
        while quiet < 6 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let now = log.lock().unwrap().len();
            quiet = if now == n && !core.is_busy(id) {
                quiet + 1
            } else {
                0
            };
            n = now;
        }
    })
    .await
    .expect("the agent finished");
}

fn command(n: usize) -> Value {
    json!({"tool_calls":[{"index":0,"id":format!("call_{n}"),"function":{"name":"run_command",
        "arguments":json!({"command":format!("seq {n}000 {n}999; seq {n}000 {n}999")}).to_string()}}]})
}

fn plan(done: usize) -> Value {
    let steps: Vec<Value> = (0..8)
        .map(|i| json!({"step":format!("Look at part {i}"),"status":if i < done {"done"} else {"pending"}}))
        .collect();
    json!({"tool_calls":[{"index":0,"id":format!("plan_{done}"),"function":{"name":"update_plan",
        "arguments":json!({"steps":steps}).to_string()}}]})
}

fn chat_script(kind: Kind, n: usize) -> Value {
    match kind {
        Kind::Turn => {
            json!({"content": format!("Answer {n}. {}", "Some words about it. ".repeat(40))})
        }
        Kind::Memory => {
            json!({"content": format!(r#"{{"memories":["Fact number {n} about the user's work"],"forget":[],"instructions":null,"soul":null}}"#)})
        }
        Kind::Summary => json!({"content": "- what was said ".repeat(80)}),
    }
}

async fn chat(kind: ProviderKind, window: usize, messages: usize) -> Vec<Seen> {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(Paths::at(dir.path()).unwrap()).await.unwrap();
    let (base, log) = serve(window, |k, _, n| chat_script(k, n)).await;
    let a = agent(&core, base, kind, AgentSettings::default()).await;
    for i in 0..messages {
        say(
            &core,
            &a.id,
            &log,
            &format!("Message {i}: tell me something else about my project, please"),
        )
        .await;
    }
    let out = log.lock().unwrap().clone();
    out
}

async fn work(kind: ProviderKind, window: usize, steps: usize) -> Vec<Seen> {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(Paths::at(dir.path()).unwrap()).await.unwrap();
    let (base, log) = serve(window, move |k, _, n| match k {
        Kind::Turn if n >= steps => json!({"content":"All done."}),
        Kind::Turn if n % 6 == 0 => plan(n / 6),
        Kind::Turn => command(n + 1),
        k => chat_script(k, n),
    })
    .await;
    let settings = AgentSettings {
        computer: opencue_core::computer::ComputerBackend::Host,
        approval_mode: ApprovalMode::Autonomous,
        auto_memory: false,
        auto_profile: false,
        ..Default::default()
    };
    let a = agent(&core, base, kind, settings).await;
    say(
        &core,
        &a.id,
        &log,
        "/plan look at every part of the project",
    )
    .await;
    let out = log.lock().unwrap().clone();
    out
}

fn report(name: &str, log: &[Seen], only_last: bool) {
    let (sent, fresh) = cost(log, 0, only_last);
    let max = log.iter().map(|s| s.text.len() / 4).max().unwrap();
    let turns: Vec<usize> = log
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind == Kind::Turn)
        .map(|(i, _)| cost(&log[..=i], i, only_last).1)
        .collect();
    let sums = log.iter().filter(|s| s.kind == Kind::Summary).count();
    println!(
        "{name}: requests {} (summaries {sums}), sent {sent}, read again {fresh}, biggest {max}",
        log.len()
    );
    println!("   new tokens before each answer: {turns:?}");
    println!(
        "   first request: tools {} system {}",
        log[0].body["tools"].to_string().len() / 4,
        log[0].body["messages"][0].to_string().len() / 4
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "prints numbers"]
async fn measure() {
    let (a, b, c, d) = tokio::join!(
        chat(ProviderKind::OpenaiCompatible, 32_768, 30),
        chat(ProviderKind::Openai, 0, 30),
        work(ProviderKind::OpenaiCompatible, 32_768, 60),
        work(ProviderKind::Openai, 0, 60),
    );
    report("chat, local 32k", &a, true);
    report("chat, cloud", &b, false);
    report("work, local 32k", &c, true);
    report("work, cloud", &d, false);
}

fn turns(log: &[Seen]) -> Vec<&Seen> {
    log.iter().filter(|s| s.kind == Kind::Turn).collect()
}

/// Every tool call has its result right after it, and no result is alone.
fn assert_paired(body: &Value) {
    let msgs = body["messages"].as_array().unwrap();
    let mut open: Vec<String> = vec![];
    for m in msgs {
        if m["role"] == "tool" {
            let id = m["tool_call_id"].as_str().unwrap();
            let at = open.iter().position(|o| o == id);
            open.remove(at.expect("a result without its call"));
        } else {
            assert!(open.is_empty(), "calls without a result: {open:?}");
            for c in m["tool_calls"].as_array().into_iter().flatten() {
                open.push(c["id"].as_str().unwrap().into());
            }
        }
    }
    assert!(open.is_empty(), "calls without a result: {open:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chat_is_not_read_again_with_every_message() {
    let (local, cloud) = tokio::join!(
        chat(ProviderKind::OpenaiCompatible, 32_768, 10),
        chat(ProviderKind::Openai, 0, 10),
    );
    for (log, only_last) in [(&local, true), (&cloud, false)] {
        assert!(log.iter().any(|s| s.kind == Kind::Memory));
        for (i, s) in log.iter().enumerate().skip(2) {
            if s.kind == Kind::Turn {
                let (_, fresh) = cost(&log[..=i], i, only_last);
                assert!(fresh < 700, "request {i} read {fresh} tokens again");
            }
        }
    }
    // What was learnt meanwhile is told at the end, with its number.
    let last = last_text(&turns(&local).last().unwrap().body);
    assert!(last.contains("Message 9"), "{last}");
    assert!(last.contains("[#9] Fact number 8"), "{last}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_task_makes_room_as_it_goes() {
    let log = work(ProviderKind::OpenaiCompatible, 32_768, 45).await;
    let (sent, fresh) = cost(&log, 0, true);
    assert!(fresh * 5 < sent, "read {fresh} of {sent} again");
    assert!(log.iter().any(|s| s.kind == Kind::Summary));
    let turns = turns(&log);
    for (i, s) in turns.iter().enumerate() {
        assert_paired(&s.body);
        assert!(s.text.len() / 3 < 32_768, "request {i} is too long");
        assert!(
            s.text.contains("look at every part of the project"),
            "request {i} lost what the user asked"
        );
        if i > 0 {
            let last = last_text(&s.body);
            assert!(last.contains("Your current plan"), "request {i}: {last}");
        }
    }
    let system = turns.last().unwrap().body["messages"][0]["content"].clone();
    assert!(system.as_str().unwrap().contains("- what was said"));
    assert!(!system.as_str().unwrap().contains("Your current plan"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_summary_does_not_stop_the_work() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(Paths::at(dir.path()).unwrap()).await.unwrap();
    let (base, log) = serve(16_384, |k, _, n| match k {
        Kind::Turn if n >= 25 => json!({"content":"All done."}),
        Kind::Turn => command(n + 1),
        _ => json!({"content":""}),
    })
    .await;
    let settings = AgentSettings {
        computer: opencue_core::computer::ComputerBackend::Host,
        approval_mode: ApprovalMode::Autonomous,
        max_steps: Some(40),
        auto_memory: false,
        auto_profile: false,
        ..Default::default()
    };
    let a = agent(&core, base, ProviderKind::OpenaiCompatible, settings).await;
    let seen = log;
    say(&core, &a.id, &seen, "count as far as you can").await;
    let log = seen.lock().unwrap().clone();
    let tries = log.iter().filter(|s| s.kind == Kind::Summary).count();
    assert!((1..=4).contains(&tries), "{tries} tries");
    let turns = turns(&log);
    assert_eq!(turns.len(), 26);
    for s in &turns {
        assert_paired(&s.body);
        assert!(s.text.contains("count as far as you can"));
    }

    // Answered again, it doesn't count on work that is gone.
    let before = log.len();
    core.regenerate_last(&a.id, None).await.unwrap();
    while core.is_busy(&a.id) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let again = seen.lock().unwrap()[before].text.clone();
    assert!(again.contains("count as far as you can") && !again.contains("(summary)"));

    // A clean chat starts from nothing: no summary, no messages.
    core.clear_thread(&a.id).await.unwrap();
    assert!(core.store.messages(&a.id, 10).await.unwrap().is_empty());
}
