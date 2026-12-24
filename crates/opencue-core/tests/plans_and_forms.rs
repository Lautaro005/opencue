//! Runs with several steps against a mock model: step limits, plans that go on while the user
//! writes, and the browser tools that need the user (uploads and private fields).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use opencue_core::browser::{BrowserHost, BrowserReply};
use opencue_core::models::{Agent, AgentSettings, ApprovalMode, Message, NewAgent, Role};
use opencue_core::paths::Paths;
use opencue_core::providers::{ProviderConfig, ProviderKind};
use opencue_core::{Core, CoreEvent};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// What the model answers, given how many turns it had before and the request.
type Script = dyn Fn(usize, &Value) -> Value + Send + Sync;

fn say(text: &str) -> Value {
    json!({ "content": text })
}

fn call(name: &str, args: Value) -> Value {
    json!({ "tool_calls": [{ "index": 0, "id": format!("call_{name}"), "function": { "name": name, "arguments": args.to_string() } }] })
}

fn plan(steps: &[(&str, &str)]) -> Value {
    let steps: Vec<Value> = steps
        .iter()
        .map(|(s, st)| json!({ "step": s, "status": st }))
        .collect();
    call("update_plan", json!({ "steps": steps }))
}

struct Bench {
    core: Arc<Core>,
    agent: Agent,
    /// Every request the model got.
    asked: Arc<Mutex<Vec<Value>>>,
    dir: tempfile::TempDir,
}

impl Bench {
    async fn new(
        settings: AgentSettings,
        script: impl Fn(usize, &Value) -> Value + Send + Sync + 'static,
    ) -> Self {
        let (base, asked) = model(Arc::new(script)).await;
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(Paths::at(dir.path()).unwrap()).await.unwrap();
        let provider = core
            .save_provider(
                ProviderConfig {
                    id: String::new(),
                    kind: ProviderKind::OpenaiCompatible,
                    name: "Mock".into(),
                    base_url: Some(base),
                    default_model: Some("mock-1".into()),
                    enabled: true,
                    has_key: false,
                },
                None,
            )
            .await
            .unwrap();
        let agent = core
            .create_agent(NewAgent {
                name: "Ada".into(),
                provider_id: Some(provider.id),
                settings: Some(AgentSettings {
                    auto_memory: false,
                    auto_profile: false,
                    browser: true,
                    ..settings
                }),
                ..Default::default()
            })
            .await
            .unwrap();
        Self {
            core,
            agent,
            asked,
            dir,
        }
    }

    /// Send something and wait for the agent to be done.
    async fn run(&self, text: &str) -> Vec<Message> {
        self.core.send_message(&self.agent.id, text).await.unwrap();
        self.done().await
    }

    async fn done(&self) -> Vec<Message> {
        tokio::time::timeout(Duration::from_secs(40), async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            while self.core.is_busy(&self.agent.id) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the run ended");
        self.core
            .store
            .messages(&self.agent.id, 1000)
            .await
            .unwrap()
    }

    fn turns(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    fn request(&self, n: usize) -> String {
        self.asked.lock().unwrap()[n]["messages"].to_string()
    }
}

async fn model(script: Arc<Script>) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let log = asked.clone();
    tokio::spawn(async move {
        loop {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (script, log) = (script.clone(), log.clone());
            tokio::spawn(async move {
                let mut buf = vec![];
                let body = loop {
                    let mut part = [0u8; 16384];
                    let k = sock.read(&mut part).await.unwrap_or(0);
                    buf.extend_from_slice(&part[..k]);
                    let Some(h) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                        if k == 0 {
                            return;
                        }
                        continue;
                    };
                    let len = String::from_utf8_lossy(&buf[..h])
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if buf.len() >= h + 4 + len || k == 0 {
                        break buf[h + 4..].to_vec();
                    }
                };
                let (kind, out) = if buf.starts_with(b"GET ") {
                    let models = json!({ "data": [{ "id": "mock-1", "context_length": 131072 }] });
                    ("application/json", models.to_string())
                } else {
                    let req: Value = serde_json::from_slice(&body).unwrap();
                    let n = {
                        let mut log = log.lock().unwrap();
                        log.push(req.clone());
                        log.len() - 1
                    };
                    let delta = json!({ "choices": [{ "delta": script(n, &req) }] });
                    (
                        "text/event-stream",
                        format!("data: {delta}\n\ndata: [DONE]\n\n"),
                    )
                };
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", out.len());
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(out.as_bytes()).await;
                sock.shutdown().await.ok();
            });
        }
    });
    (format!("http://{addr}/v1"), asked)
}

fn stopped_after(msgs: &[Message]) -> Option<String> {
    msgs.iter()
        .find(|m| m.role == Role::Event && m.content.contains("tool steps"))
        .map(|m| m.content.clone())
}

// ---------- step limits ----------

/// A model that never stops working: every step is a different call.
fn endless(n: usize, _: &Value) -> Value {
    call("remember", json!({ "text": format!("Fact number {n}") }))
}

#[tokio::test]
async fn the_step_limit_is_the_agents_or_everyones_or_the_usual() {
    let b = Bench::new(Default::default(), endless).await;
    let core = &b.core;
    assert_eq!(core.step_limits(&b.agent).await, (16, 80));
    let all = [("max_steps", "4"), ("max_plan_steps", "7")];
    for (key, value) in all {
        core.store.set_setting(key, value).await.unwrap();
    }
    assert_eq!(core.step_limits(&b.agent).await, (4, 7));
    let msgs = b.run("go").await;
    assert_eq!(b.turns(), 4);
    assert_eq!(
        stopped_after(&msgs).unwrap(),
        "Ada stopped after 4 tool steps."
    );

    let mut own = b.agent.clone();
    own.settings.max_steps = Some(2);
    assert_eq!(core.step_limits(&own).await, (2, 7));
    // What makes no sense is brought into range.
    own.settings.max_steps = Some(0);
    own.settings.max_plan_steps = Some(9_999_999);
    assert_eq!(core.step_limits(&own).await, (1, 1000));
}

#[tokio::test]
async fn a_plan_the_agent_makes_by_itself_gets_the_steps_of_a_plan() {
    let limits = AgentSettings {
        max_steps: Some(3),
        max_plan_steps: Some(8),
        ..Default::default()
    };
    let b = Bench::new(limits, |n, req| match n {
        1 => plan(&[("Look", "doing"), ("Write", "pending")]),
        n => endless(n, req),
    })
    .await;
    let msgs = b.run("something long").await;
    assert_eq!(b.turns(), 8);
    assert!(stopped_after(&msgs).unwrap().contains("8 tool steps"));
    // From there on it is told to carry the plan out like a /plan.
    let saved = msgs
        .iter()
        .find(|m| m.role == Role::Tool && m.content.starts_with("Plan saved"))
        .unwrap();
    assert!(saved.content.contains("plan card"), "{}", saved.content);
}

// ---------- writing in the middle of a plan ----------

#[tokio::test]
async fn a_message_sent_during_a_plan_joins_it_and_the_plan_goes_on() {
    let b = Bench::new(Default::default(), |n, _| match n {
        0 => plan(&[("Look", "doing"), ("Write", "pending")]),
        // Here the user writes.
        1 => call("ask_user", json!({ "question": "Blue or red?" })),
        // Answers and forgets that it was working: the plan has to go on by itself.
        2 => say("Sure, I'll make it short."),
        3 => plan(&[("Look", "done"), ("Write it short", "doing")]),
        4 => plan(&[("Look", "done"), ("Write it short", "done")]),
        _ => say("All done."),
    })
    .await;
    let mut events = b.core.subscribe();
    b.core
        .send_message(&b.agent.id, "/plan write the report")
        .await
        .unwrap();
    let q = question(&mut events).await;
    let sent = b
        .core
        .send_message(&b.agent.id, "and keep it short")
        .await
        .unwrap();
    assert_eq!(sent.status, "queued");
    b.core.answer_question(&q.id, "blue").await;
    let msgs = b.done().await;

    assert_eq!(b.turns(), 6);
    let joined = msgs
        .iter()
        .find(|m| m.content == "and keep it short")
        .unwrap();
    assert_eq!(joined.status, "joined");
    assert_eq!(msgs.last().unwrap().content, "All done.");
    // It was read at the next step, with a note that the plan goes on...
    let read = b.request(2);
    assert!(read.contains("and keep it short") && read.contains("The plan goes on"));
    // ...and as the agent stopped there, it was asked to continue, without the user seeing it.
    assert!(b.request(3).contains("the plan still has steps to do"));
    assert!(!msgs
        .iter()
        .any(|m| m.content.contains("still has steps to do")));
}

#[tokio::test]
async fn an_agent_that_stops_because_the_user_said_so_is_only_asked_once() {
    let b = Bench::new(Default::default(), |n, _| match n {
        0 => plan(&[("Look", "doing"), ("Write", "pending")]),
        1 => call("ask_user", json!({ "question": "Blue or red?" })),
        _ => say("Waiting for you."),
    })
    .await;
    let mut events = b.core.subscribe();
    b.core
        .send_message(&b.agent.id, "/plan write the report")
        .await
        .unwrap();
    let q = question(&mut events).await;
    b.core
        .send_message(&b.agent.id, "wait a moment")
        .await
        .unwrap();
    b.core.answer_question(&q.id, "blue").await;
    b.done().await;
    assert_eq!(b.turns(), 4);
}

#[tokio::test]
async fn a_long_plan_never_loses_sight_of_what_was_asked() {
    let limits = AgentSettings {
        max_plan_steps: Some(200),
        ..Default::default()
    };
    let b = Bench::new(limits, |n, _| {
        if n < 60 {
            plan(&[(&format!("Part {n}"), "doing"), ("Close", "pending")])
        } else if n == 60 {
            plan(&[("Close", "done")])
        } else {
            say("Finished.")
        }
    })
    .await;
    let msgs = b.run("/plan the ZEBRA report").await;
    assert!(msgs.len() > 120);
    assert!(stopped_after(&msgs).is_none());
    let last = b.turns() - 1;
    assert_eq!(b.request(last).matches("ZEBRA").count(), 1);
}

// ---------- the browser tools that need the user ----------

/// A page that logs what the app does to it.
#[derive(Default)]
struct Page {
    log: Mutex<Vec<(String, Value)>>,
}

#[async_trait]
impl BrowserHost for Page {
    async fn run(&self, _: &str, action: &str, args: Value) -> anyhow::Result<BrowserReply> {
        self.log
            .lock()
            .unwrap()
            .push((action.to_string(), args.clone()));
        Ok(match action {
            "where" => "https://campus.example".to_string(),
            "fields" => json!({
                "origin": "https://campus.example",
                "fields": [
                    { "index": 3, "label": "Email", "secret": false, "sig": "a" },
                    { "index": 4, "label": "Password", "secret": true, "sig": "b" }
                ]
            })
            .to_string(),
            "upload" => {
                let path = args["files"][0]["path"].as_str().unwrap();
                assert_eq!(std::fs::read_to_string(path).unwrap(), "my homework");
                "Gave the page the file.".into()
            }
            _ => "Done.".into(),
        }
        .into())
    }
}

impl Page {
    fn on(core: &Arc<Core>) -> Arc<Self> {
        let page = Arc::new(Self::default());
        core.set_browser_host(page.clone());
        page
    }

    fn args(&self, action: &str) -> Option<Value> {
        let log = self.log.lock().unwrap();
        log.iter()
            .find(|(a, _)| a == action)
            .map(|(_, v)| v.clone())
    }
}

async fn question(
    events: &mut tokio::sync::broadcast::Receiver<CoreEvent>,
) -> opencue_core::bridge::Question {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Ok(CoreEvent::QuestionRequested { question }) = events.recv().await {
                return question;
            }
        }
    })
    .await
    .expect("the user was asked")
}

/// Every file under a folder that has this text in it.
fn files_with(dir: &std::path::Path, needle: &str) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(files_with(&p, needle));
        } else if std::fs::read(&p).is_ok_and(|b| {
            b.windows(needle.len())
                .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
        }) {
            out.push(p);
        }
    }
    out
}

fn sign_in(n: usize, _: &Value) -> Value {
    match n {
        0 => call(
            "browser_credentials",
            json!({ "fields": [3, 4], "reason": "To hand in the work" }),
        ),
        _ => say("Ready."),
    }
}

#[tokio::test]
async fn what_the_user_writes_in_a_form_reaches_the_page_and_nobody_else() {
    let b = Bench::new(Default::default(), sign_in).await;
    let page = Page::on(&b.core);
    let mut events = b.core.subscribe();
    b.core
        .send_message(&b.agent.id, "hand it in")
        .await
        .unwrap();
    let q = question(&mut events).await;
    assert_eq!(q.kind, "credentials");
    assert_eq!(q.site, "campus.example");
    assert_eq!(q.body, "To hand in the work");
    assert_eq!(q.fields[0].label, "Email");
    assert!(q.fields[1].secret);

    // It can't be answered like the other questions: that text would go to the agent.
    b.core.answer_question(&q.id, "hunter2-ZEBRA").await;
    assert!(page.args("fill").is_none());
    let secret = vec!["ada@example.com".to_string(), "hunter2-ZEBRA".to_string()];
    b.core
        .submit_credentials(&q.id, secret.clone())
        .await
        .unwrap();
    let msgs = b.done().await;

    assert_eq!(page.args("fill").unwrap()["values"], json!(secret));
    let told = msgs.iter().find(|m| m.role == Role::Tool).unwrap();
    assert_eq!(told.status, "done", "{}", told.content);
    assert!(told
        .content
        .contains("“Email”, “Password” on campus.example"));
    let requests = format!("{:?}", b.asked.lock().unwrap());
    while let Ok(ev) = events.try_recv() {
        let ev = serde_json::to_string(&ev).unwrap();
        assert!(!ev.contains("hunter2"), "{ev}");
    }
    for value in &secret {
        assert!(!requests.contains(value.as_str()), "the model got it");
        // The database with its journal, logs, workspace, memory...
        assert_eq!(
            files_with(b.dir.path(), value),
            Vec::<std::path::PathBuf>::new()
        );
    }
    // Used once: it can't be sent again.
    assert!(!b.core.submit_credentials(&q.id, secret).await.unwrap());
}

#[tokio::test]
async fn refusing_a_form_writes_nothing() {
    let b = Bench::new(Default::default(), sign_in).await;
    let page = Page::on(&b.core);
    let mut events = b.core.subscribe();
    b.core
        .send_message(&b.agent.id, "hand it in")
        .await
        .unwrap();
    let q = question(&mut events).await;
    assert!(b
        .core
        .submit_credentials(&q.id, vec!["only one".into()])
        .await
        .is_err());
    assert!(b.core.answer_question(&q.id, "rejected").await);
    let msgs = b.done().await;
    assert!(page.args("fill").is_none());
    let told = msgs.iter().find(|m| m.role == Role::Tool).unwrap();
    assert!(told.content.contains("chose not to"), "{}", told.content);
}

fn hand_in(n: usize, _: &Value) -> Value {
    match n {
        0 => call(
            "browser_upload",
            json!({ "files": ["homework.txt"], "index": 7 }),
        ),
        _ => say("Ready."),
    }
}

async fn with_homework(b: &Bench) {
    use base64::Engine;
    b.core
        .send_message_with_files(
            &b.agent.id,
            "hand it in",
            &[opencue_core::models::NewAttachment {
                name: "homework.txt".into(),
                data: base64::engine::general_purpose::STANDARD.encode("my homework"),
            }],
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn a_file_of_the_chat_goes_to_the_site_once_the_user_agrees() {
    for mode in [ApprovalMode::Ask, ApprovalMode::Critical] {
        for agrees in [true, false] {
            let settings = AgentSettings {
                approval_mode: mode.clone(),
                ..Default::default()
            };
            let b = Bench::new(settings, hand_in).await;
            let page = Page::on(&b.core);
            let mut events = b.core.subscribe();
            with_homework(&b).await;
            let q = question(&mut events).await;
            assert_eq!(q.kind, "permission");
            assert!(q.body.contains("campus.example") && q.body.contains("homework.txt"));
            assert!(page.args("upload").is_none());
            b.core
                .answer_question(&q.id, if agrees { "approved" } else { "rejected" })
                .await;
            let msgs = b.done().await;
            let told = msgs.iter().find(|m| m.role == Role::Tool).unwrap();
            if agrees {
                assert_eq!(told.status, "done", "{}", told.content);
                let sent = page.args("upload").unwrap();
                assert_eq!(sent["index"], 7);
                assert_eq!(sent["origin"], "https://campus.example");
            } else {
                assert!(told.content.contains("rejected"), "{}", told.content);
                assert!(page.args("upload").is_none());
            }
        }
    }
}

#[tokio::test]
async fn an_agent_that_only_reads_uploads_nothing() {
    let settings = AgentSettings {
        approval_mode: ApprovalMode::ReadOnly,
        ..Default::default()
    };
    let b = Bench::new(settings, hand_in).await;
    let page = Page::on(&b.core);
    with_homework(&b).await;
    let msgs = b.done().await;
    assert!(page.args("upload").is_none());
    assert_eq!(
        msgs.iter().find(|m| m.role == Role::Tool).unwrap().status,
        "error"
    );
}
