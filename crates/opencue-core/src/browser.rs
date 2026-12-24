//! The built-in browser: a webview pane inside the app's Computer panel that an agent can drive
//! (open a page, read it, click, type) while the user watches. The desktop app owns the webview
//! and implements [`BrowserHost`]; this module holds the rules around it: which pages may be
//! opened, the approval card for a new site, and the hop from a CLI agent's tool server (a
//! separate process) to the running app through the `bridge` table.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::bridge::QField;
use crate::db::{new_id, now};
use crate::events::CoreEvent;
use crate::models::{Agent, ApprovalMode, Verdict};
use crate::tools::{
    arg_str, ToolOutput, BROWSER_CLICK, BROWSER_CLOSE, BROWSER_CREDENTIALS, BROWSER_OPEN,
    BROWSER_PRESS, BROWSER_READ, BROWSER_SCREENSHOT, BROWSER_SCROLL, BROWSER_SNAPSHOT,
    BROWSER_TABS, BROWSER_TYPE, BROWSER_UPLOAD, BROWSER_WAIT,
};
use crate::Core;

const POLL: Duration = Duration::from_millis(400);

/// Marks an answer that carries a file, on its way through the `bridge` table.
const WITH_FILE: char = '\u{1f}';

/// What a browser action answers: text the agent reads and, for a screenshot, the picture.
#[derive(Debug, Clone, Default)]
pub struct BrowserReply {
    pub text: String,
    /// Its type (`image/png`, `image/jpeg`) and bytes.
    pub image: Option<(String, Vec<u8>)>,
}

impl From<String> for BrowserReply {
    fn from(text: String) -> Self {
        Self { text, image: None }
    }
}

impl From<&str> for BrowserReply {
    fn from(text: &str) -> Self {
        text.to_string().into()
    }
}

/// What the desktop app does for the browser tools. Every agent has its own tabs. `action` is the
/// tool's name without `browser_` (`open`, `snapshot`, `read`, `click`, `type`, `press`, `scroll`,
/// `wait`, `tabs`, `screenshot`, `close`), or one of the parts of the ones that need the user:
///
/// - `where` (`index`?) answers the origin of the page, or of the frame that element is in;
/// - `fields` (`fields`) answers a [`FormFields`] as JSON;
/// - `fill` (`form`, `values`) writes them in the page, keeps them out of everything the page says
///   from then on, and answers nothing about them;
/// - `upload` (`files`: `[{name, mime, path}]`, `index`?, `origin`) gives files to the page.
#[async_trait]
pub trait BrowserHost: Send + Sync {
    async fn run(&self, agent_id: &str, action: &str, args: Value) -> anyhow::Result<BrowserReply>;
}

/// The page address an agent may open: http(s) only, and not this computer or its network.
pub fn checked_url(raw: &str) -> anyhow::Result<url::Url> {
    let raw = raw.trim();
    let with_scheme = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("https://{raw}")
    };
    let url =
        url::Url::parse(&with_scheme).map_err(|e| anyhow::anyhow!("not a web address: {e}"))?;
    anyhow::ensure!(
        matches!(url.scheme(), "http" | "https"),
        "only http and https pages can be opened"
    );
    let host = url
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("the address has no host"))?
        .to_lowercase();
    anyhow::ensure!(
        !is_local_host(&host),
        "pages on this computer or its network can't be opened"
    );
    Ok(url)
}

pub(crate) fn is_local_host(host: &str) -> bool {
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return true;
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1])
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xfe00) == 0xfc00
            }
        };
    }
    false
}

/// The fields of a page the user is about to fill in, named by the page itself.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FormFields {
    /// Who gets the values. They are only written while the page is still from here.
    pub origin: String,
    pub fields: Vec<FormField>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FormField {
    pub index: u64,
    pub label: String,
    pub secret: bool,
    /// How to find it again if the page draws it anew while the user writes.
    #[serde(default)]
    pub sig: String,
}

/// Longest a request from another process waits for the app: the user may have to fill in a form.
const REMOTE_WAIT: Duration = Duration::from_secs(120);
const REMOTE_WAIT_USER: Duration = Duration::from_secs(65 * 60);

/// `https://example.com` as a person reads it; one without encryption keeps its `http://`.
fn site_name(origin: &str) -> &str {
    origin.strip_prefix("https://").unwrap_or(origin)
}

impl Core {
    /// Give the app's webview to the core (the desktop app does this at startup).
    pub fn set_browser_host(&self, host: Arc<dyn BrowserHost>) {
        *self.browser_host.lock().unwrap() = Some(host);
    }

    /// Run one browser tool for an agent.
    pub(crate) async fn browser_tool(
        self: &Arc<Self>,
        thread_id: &str,
        agent: &Agent,
        name: &str,
        args: &Value,
        token: Option<&CancellationToken>,
    ) -> anyhow::Result<ToolOutput> {
        anyhow::ensure!(
            agent.settings.browser,
            "the browser is off for this agent: turn it on in its profile → Computer"
        );
        let action = name.trim_start_matches("browser_");
        let mut args = args.clone();
        if name == BROWSER_OPEN {
            let url = checked_url(arg_str(&args, "url").unwrap_or_default())?;
            let host = url.host_str().unwrap_or_default().to_string();
            // A site the agent hasn't used yet asks first (unless it runs fully autonomous).
            let key = format!("{}|{host}", agent.id);
            let known = self.browser_allowed.lock().unwrap().contains(&key);
            if !known && agent.settings.approval_mode == ApprovalMode::Ask {
                // opening a site only asks in "ask" mode
                let ok = self
                    .ask_permission(
                        "",
                        agent,
                        "",
                        &format!(
                            "Open {host} in the browser and use it (read, click, type).\n{url}"
                        ),
                        token,
                    )
                    .await?;
                anyhow::ensure!(
                    ok,
                    "The user rejected opening {host}. Don't open it; adapt or tell them what you can do instead."
                );
            }
            self.browser_allowed.lock().unwrap().insert(key);
            args["url"] = json!(url.as_str());
        }
        if name == BROWSER_UPLOAD {
            args = self.prepare_upload(thread_id, agent, &args, token).await?;
        }
        if args.is_object() {
            // The pointer drawn over the page carries the agent's name and color.
            args["agent_name"] = json!(agent.name);
            args["agent_color"] = json!(agent.avatar.color);
        }
        // The Computer panel opens by itself on the Browser tab.
        self.emit(CoreEvent::BrowserActivity {
            agent_id: agent.id.clone(),
        });
        if self.primary {
            return self.browser_here(agent, action, args, token).await;
        }
        self.browser_remote(agent, action, args, token).await
    }

    /// Run an action on the app's webview, in the process that has it.
    async fn browser_here(
        &self,
        agent: &Agent,
        action: &str,
        mut args: Value,
        token: Option<&CancellationToken>,
    ) -> anyhow::Result<ToolOutput> {
        let host = self.browser_host.lock().unwrap().clone();
        let host = host
            .ok_or_else(|| anyhow::anyhow!("the browser is only available in the desktop app"))?;
        match action {
            "credentials" => {
                return self
                    .browser_credentials(host.as_ref(), agent, args, token)
                    .await
                    .map(Into::into)
            }
            // Only this process writes in private fields, with what the user put in the form.
            "fill" => anyhow::bail!("unknown browser action"),
            "upload" => {
                let files: Vec<crate::models::Attachment> =
                    serde_json::from_value(args["files"].take()).unwrap_or_default();
                let mut list = vec![];
                for a in &files {
                    anyhow::ensure!(
                        a.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'),
                        "not a file"
                    );
                    let path = self
                        .paths()
                        .attachment_file(&a.id, &crate::files::clean_name(&a.name));
                    list.push(json!({ "name": a.name, "mime": a.mime, "path": path }));
                }
                args["files"] = json!(list);
            }
            _ => {}
        }
        let reply = host.run(&agent.id, action, args).await?;
        self.browser_output(reply)
    }

    /// The files of an upload and the user's permission to send them to that site.
    async fn prepare_upload(
        self: &Arc<Self>,
        thread_id: &str,
        agent: &Agent,
        args: &Value,
        token: Option<&CancellationToken>,
    ) -> anyhow::Result<Value> {
        // Some models send one name instead of a list.
        let names: Vec<String> = match &args["files"] {
            Value::String(s) => vec![s.clone()],
            v => serde_json::from_value(v.clone()).unwrap_or_default(),
        };
        let names: Vec<String> = names
            .into_iter()
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .collect();
        anyhow::ensure!(
            !names.is_empty(),
            "`files` is required: names of files of the chat, or paths in your workspace"
        );
        anyhow::ensure!(names.len() <= 10, "up to 10 files at a time");
        let mode = &agent.settings.approval_mode;
        // Like sending an email: what leaves this computer can't be taken back.
        let verdict = mode.verdict(true, true);
        anyhow::ensure!(
            verdict != Verdict::Block,
            "uploading files is off for this agent: it can only read"
        );
        let index = args.get("index").cloned().unwrap_or_default();
        let ask = json!({ "index": index });
        let origin = if self.primary {
            self.browser_here(agent, "where", ask, token).await?
        } else {
            self.browser_remote(agent, "where", ask, token).await?
        }
        .text;
        let files = self.files_to_upload(thread_id, agent, &names).await?;
        if verdict == Verdict::Ask {
            let list: Vec<String> = files
                .iter()
                .map(|a| format!("{} ({})", a.name, crate::files::human_size(a.size)))
                .collect();
            let site = site_name(&origin);
            let ok = self
                .ask_permission(
                    "",
                    agent,
                    "",
                    &format!("Upload to {site}:\n{}", list.join("\n")),
                    token,
                )
                .await?;
            anyhow::ensure!(
                ok,
                "The user rejected uploading that to {site}. Don't upload it; adapt or ask what they prefer."
            );
        }
        Ok(json!({ "files": files, "index": index, "origin": origin }))
    }

    /// Ask the user for what a page wants to know about them and write it there. The agent is told
    /// which fields were filled in, never with what.
    async fn browser_credentials(
        &self,
        host: &dyn BrowserHost,
        agent: &Agent,
        mut args: Value,
        token: Option<&CancellationToken>,
    ) -> anyhow::Result<String> {
        if args["fields"].is_u64() {
            args["fields"] = json!([args["fields"]]);
        }
        let asked = args["fields"].as_array().map_or(0, Vec::len);
        anyhow::ensure!(
            (1..=8).contains(&asked),
            "`fields` is required: the numbers of the fields in the last snapshot (up to 8)"
        );
        let form = host.run(&agent.id, "fields", args.clone()).await?.text;
        let form: FormFields = serde_json::from_str(&form)
            .map_err(|_| anyhow::anyhow!("those fields can't be filled in from here"))?;
        let site = site_name(&form.origin).to_string();
        let shown: Vec<QField> = form
            .fields
            .iter()
            .map(|f| QField {
                label: f.label.clone(),
                secret: f.secret,
            })
            .collect();
        let reason: String = arg_str(&args, "reason")
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect();
        let values = self
            .ask_credentials(agent, &site, &reason, &shown, token)
            .await?
            .ok_or_else(|| {
                anyhow::anyhow!("The user chose not to fill that in for {site}. Don't insist: go on without it, or ask how they want to proceed.")
            })?;
        args["form"] = json!(form);
        args["values"] = json!(values);
        host.run(&agent.id, "fill", args).await?;
        let labels: Vec<String> = shown.iter().map(|f| format!("“{}”", f.label)).collect();
        Ok(format!(
            "The user filled in {} on {site}. You can't see what they wrote and it is hidden from what you read of the pages. Now use the page's own button to go on, and take a snapshot.",
            labels.join(", ")
        ))
    }

    /// A picture is kept like any file of the chat, so the model, the app and later turns see it.
    fn browser_output(&self, reply: BrowserReply) -> anyhow::Result<ToolOutput> {
        let mut out = ToolOutput::from(reply.text);
        if let Some((mime, bytes)) = reply.image {
            let ext = if mime == "image/jpeg" { "jpg" } else { "png" };
            out.files
                .push(self.keep_file(&format!("screenshot.{ext}"), &bytes)?);
        }
        Ok(out)
    }

    /// From a tool server process: ask the running app to do it.
    async fn browser_remote(
        &self,
        agent: &Agent,
        action: &str,
        args: Value,
        token: Option<&CancellationToken>,
    ) -> anyhow::Result<ToolOutput> {
        let wait = if action == "credentials" {
            REMOTE_WAIT_USER
        } else {
            REMOTE_WAIT
        };
        let id = new_id();
        sqlx::query("INSERT INTO bridge (id, kind, agent_id, thread_id, payload, status, created_at) VALUES (?, 'browser', ?, NULL, ?, 'pending', ?)")
            .bind(&id)
            .bind(&agent.id)
            .bind(json!({ "action": action, "args": args }).to_string())
            .bind(now())
            .execute(&self.store.db)
            .await?;
        let started = std::time::Instant::now();
        loop {
            tokio::time::sleep(POLL).await;
            let row: Option<(String, Option<String>)> =
                sqlx::query_as("SELECT status, result FROM bridge WHERE id = ?")
                    .bind(&id)
                    .fetch_optional(&self.store.db)
                    .await?;
            match row {
                Some((s, result)) if s == "done" => {
                    let text = result.unwrap_or_default();
                    return match text.strip_prefix("Error: ") {
                        Some(e) => Err(anyhow::anyhow!("{e}")),
                        None => Ok(unpack(&text)),
                    };
                }
                Some((s, _)) if s == "cancelled" => {
                    anyhow::bail!("The browser request was cancelled.")
                }
                None => anyhow::bail!("The browser request disappeared."),
                _ => {}
            }
            anyhow::ensure!(
                !token.is_some_and(CancellationToken::is_cancelled),
                "Cancelled."
            );
            anyhow::ensure!(
                started.elapsed() < wait,
                "The app did not answer. Is OpenCue open?"
            );
        }
    }

    /// The app side of [`Core::browser_remote`].
    pub(crate) async fn browser_serve(&self, agent_id: &str, payload: &str) -> String {
        let v: Value = serde_json::from_str(payload).unwrap_or_default();
        let action = v.get("action").and_then(Value::as_str).unwrap_or_default();
        let args = v.get("args").cloned().unwrap_or_default();
        let out = match self.store.get_agent(agent_id).await {
            Ok(agent) => {
                // The other process can't say that the run was stopped, and a form would stay open:
                // it goes away with the work that asked for it.
                let token = CancellationToken::new();
                let working = || self.active_threads.lock().unwrap().contains_key(agent_id);
                let stopped = async {
                    if !working() {
                        return std::future::pending().await;
                    }
                    while working() {
                        tokio::time::sleep(POLL).await;
                    }
                    token.cancel();
                    std::future::pending::<()>().await
                };
                tokio::select! {
                    out = self.browser_here(&agent, action, args, Some(&token)) => out,
                    _ = stopped => unreachable!("it never ends"),
                }
            }
            Err(e) => Err(e),
        };
        match out {
            Ok(out) => pack(&out),
            Err(e) => format!("Error: {e:#}"),
        }
    }
}

/// A tool's answer as one text for the `bridge` table, and back.
fn pack(out: &ToolOutput) -> String {
    if out.files.is_empty() {
        return out.text.clone();
    }
    format!(
        "{WITH_FILE}{}",
        json!({ "text": out.text, "files": out.files })
    )
}

fn unpack(raw: &str) -> ToolOutput {
    raw.strip_prefix(WITH_FILE)
        .and_then(|r| serde_json::from_str::<Value>(r).ok())
        .map(|v| ToolOutput {
            text: v["text"].as_str().unwrap_or_default().to_string(),
            files: serde_json::from_value(v["files"].clone()).unwrap_or_default(),
        })
        .unwrap_or_else(|| raw.to_string().into())
}

/// The browser tools an agent with the switch on gets.
pub fn is_browser_tool(name: &str) -> bool {
    matches!(
        name,
        BROWSER_OPEN
            | BROWSER_SNAPSHOT
            | BROWSER_READ
            | BROWSER_CLICK
            | BROWSER_TYPE
            | BROWSER_PRESS
            | BROWSER_SCROLL
            | BROWSER_WAIT
            | BROWSER_TABS
            | BROWSER_SCREENSHOT
            | BROWSER_CLOSE
            | BROWSER_UPLOAD
            | BROWSER_CREDENTIALS
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_survives_the_trip_between_processes() {
        let out = ToolOutput {
            text: "Picture".into(),
            files: vec![crate::models::Attachment {
                id: "a".into(),
                name: "screenshot.png".into(),
                mime: "image/png".into(),
                size: 3,
                artifact: None,
            }],
        };
        let back = unpack(&pack(&out));
        assert_eq!((back.text.as_str(), back.files), ("Picture", out.files));
        assert_eq!(unpack("plain").text, "plain");
    }

    #[test]
    fn only_public_web_pages_open() {
        assert_eq!(
            checked_url("example.com/a?b=1").unwrap().as_str(),
            "https://example.com/a?b=1"
        );
        assert!(checked_url("http://example.com").is_ok());
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "http://localhost:7777",
            "http://127.0.0.1",
            "http://192.168.1.1/admin",
            "http://10.0.0.5",
            "http://[::1]/",
            "http://printer.local",
            "http://169.254.169.254/latest",
        ] {
            assert!(checked_url(bad).is_err(), "{bad} should be refused");
        }
    }
}
