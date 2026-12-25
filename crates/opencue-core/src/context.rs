//! How much a model can read at once (its context window) and fitting an agent's work inside it.
//!
//! Cloud models have room to spare and keep OpenCue's usual sizes. A model on this computer reads
//! what its server was started with, often a few thousand tokens whatever the model was trained
//! for: the window is asked to the server, and the summary point, tool results, files, history and
//! even which tools are offered follow from it. The user can also set the number by hand in the
//! agent's profile, for any model.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use crate::providers::{ChatMessage, ChatRole, ProviderConfig, ProviderKind, ToolSpec};

/// Assumed for a local model whose server doesn't say: what Ollama and LM Studio start with on a
/// modest computer. Too small wastes room; too big and the first message already doesn't fit.
pub const ASSUMED: usize = 4_096;
/// What the user may set by hand.
pub const MANUAL: std::ops::RangeInclusive<usize> = 1_024..=2_000_000;

const KNOWN_FOR: Duration = Duration::from_secs(45);
const UNKNOWN_FOR: Duration = Duration::from_secs(8);
/// How long a limit learnt from a server's own error is remembered.
const LEARNT_FOR: Duration = Duration::from_secs(20 * 60);

/// Where a window's size comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The user set it.
    Manual,
    /// The server said it.
    Measured,
    /// The server didn't say: [`ASSUMED`].
    Assumed,
    /// A cloud model or a CLI: nothing to adjust.
    Cloud,
}

/// A model's window, in tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Window {
    pub tokens: Option<usize>,
    pub source: Source,
    /// The most the model was trained for, when the server says.
    pub max: Option<usize>,
}

impl Window {
    pub const CLOUD: Window = Window {
        tokens: None,
        source: Source::Cloud,
        max: None,
    };
}

/// The kinds of provider whose window depends on how their server was started.
pub fn is_local(cfg: &ProviderConfig) -> bool {
    match cfg.kind {
        ProviderKind::Ollama
        | ProviderKind::Lmstudio
        | ProviderKind::Llamacpp
        | ProviderKind::LlamaApp => true,
        // A custom server is a local one when it is on this computer or its network.
        ProviderKind::OpenaiCompatible => cfg
            .effective_base_url()
            .and_then(|u| url::Url::parse(&u).ok())
            .and_then(|u| u.host_str().map(str::to_string))
            .is_some_and(|h| crate::browser::is_local_host(&h.to_lowercase())),
        _ => false,
    }
}

// ---------- asking the servers ----------

fn num(v: &Value) -> Option<usize> {
    v.as_u64().filter(|n| *n > 0).map(|n| n as usize)
}

/// The entry of a model in a list (`data` or `models`), by any of the names servers use.
fn entry<'a>(v: &'a Value, model: &str) -> Option<&'a Value> {
    let bare = |s: &str| s.strip_suffix(":latest").unwrap_or(s).to_string();
    let want = bare(model);
    ["data", "models"]
        .iter()
        .filter_map(|k| v[*k].as_array())
        .flatten()
        .find(|m| {
            ["id", "key", "name", "model"]
                .iter()
                .filter_map(|k| m[*k].as_str())
                .any(|n| bare(n) == want)
                || m["loaded_instances"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|i| i["id"].as_str() == Some(model))
        })
}

/// llama.cpp: `(window, trained for)` from its model list. `context_length` is what one request
/// can use; older builds only show how the server was started.
fn llamacpp_list(v: &Value, model: &str) -> (Option<usize>, Option<usize>) {
    let Some(m) = entry(v, model) else {
        return (None, None);
    };
    let trained = num(&m["meta"]["n_ctx_train"]);
    let from_args = || {
        let args = m["status"]["args"].as_array()?;
        let args: Vec<&str> = args.iter().filter_map(Value::as_str).collect();
        let value = |names: &[&str]| {
            args.iter().enumerate().rev().find_map(|(i, a)| {
                names
                    .iter()
                    .find_map(|n| a.strip_prefix(&format!("{n}=")))
                    .or_else(|| names.contains(a).then(|| args.get(i + 1).copied())?)
                    .and_then(|x| x.parse::<usize>().ok())
            })
        };
        let ctx = value(&["-c", "-ctx", "--ctx-size"]).filter(|n| *n > 0)?;
        Some(ctx / value(&["-np", "--parallel"]).unwrap_or(1).max(1))
    };
    (
        num(&m["context_length"])
            .or_else(|| num(&m["meta"]["n_ctx"]))
            .or_else(|| num(&m["max_model_len"])) // vLLM and friends
            .or_else(from_args),
        trained,
    )
}

/// Ollama: the window of a model that is loaded right now (`/api/ps`).
fn ollama_loaded(v: &Value, model: &str) -> Option<usize> {
    num(&entry(v, model)?["context_length"])
}

/// Ollama: `(num_ctx set in the model, trained for)` from `/api/show`.
fn ollama_show(v: &Value) -> (Option<usize>, Option<usize>) {
    let set = v["parameters"].as_str().and_then(|p| {
        p.lines()
            .find_map(|l| l.trim().strip_prefix("num_ctx"))
            .and_then(|n| n.trim().trim_matches('"').parse().ok())
    });
    let max = v["model_info"].as_object().and_then(|o| {
        o.iter()
            .find(|(k, _)| k.ends_with(".context_length"))
            .and_then(|(_, n)| num(n))
    });
    (set, max)
}

/// LM Studio: `(window of the loaded copy, trained for)`, from its own API (v1, then the older v0).
fn lmstudio_list(v: &Value, model: &str) -> (Option<usize>, Option<usize>) {
    let Some(m) = entry(v, model) else {
        return (None, None);
    };
    let copies = m["loaded_instances"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let copy = copies
        .iter()
        .find(|i| i["id"].as_str() == Some(model))
        .or_else(|| copies.first());
    (
        copy.and_then(|i| num(&i["config"]["context_length"]))
            .or_else(|| num(&m["loaded_context_length"])),
        num(&m["max_context_length"]),
    )
}

type Remembered = HashMap<String, (Instant, Option<usize>, Option<usize>)>;

fn remembered() -> &'static Mutex<Remembered> {
    static R: std::sync::OnceLock<Mutex<Remembered>> = std::sync::OnceLock::new();
    R.get_or_init(Default::default)
}

fn learnt() -> &'static Mutex<HashMap<String, (Instant, usize)>> {
    static L: std::sync::OnceLock<Mutex<HashMap<String, (Instant, usize)>>> =
        std::sync::OnceLock::new();
    L.get_or_init(Default::default)
}

/// Keep the limit a server gave in an error.
pub fn learn(provider_id: &str, model: &str, tokens: usize) {
    learnt()
        .lock()
        .unwrap()
        .insert(format!("{provider_id}|{model}"), (Instant::now(), tokens));
}

/// The limit in an error about a request that didn't fit: `Some(None)` when it is one of those
/// but says no number.
pub fn overflow(error: &str) -> Option<Option<usize>> {
    let low = error.to_lowercase();
    let about = low.contains("context")
        && [
            "exceed",
            "too long",
            "too large",
            "maximum context",
            "n_ctx",
            "overflow",
            "larger than",
            "greater than",
            "not enough",
        ]
        .iter()
        .any(|w| low.contains(w));
    if !about {
        return None;
    }
    let find = |re: &str| {
        regex::Regex::new(re)
            .expect("regex")
            .captures(&low)
            .and_then(|c| c[1].replace([',', '.'], "").parse::<usize>().ok())
            .filter(|n| *n >= 256)
    };
    Some(
        find(r#"n_ctx[^0-9a-z]{1,6}(\d[\d,.]*)"#)
            .or_else(|| find(r"maximum context length (?:is|of) (\d[\d,.]*)"))
            .or_else(|| find(r"context (?:size|length|window)[^0-9]{0,24}(\d[\d,.]*)")),
    )
}

struct Asker {
    http: reqwest::Client,
    /// The server's address without `/v1`.
    base: String,
    key: Option<String>,
}

impl Asker {
    fn new(cfg: &ProviderConfig, key: Option<String>) -> Option<Self> {
        let base = cfg.effective_base_url()?;
        let base = base.trim_end_matches('/');
        Some(Self {
            http: reqwest::Client::builder()
                .connect_timeout(Duration::from_millis(1500))
                .timeout(Duration::from_secs(4))
                .build()
                .ok()?,
            base: base.strip_suffix("/v1").unwrap_or(base).to_string(),
            key: key.filter(|k| !k.is_empty()),
        })
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> Option<Value> {
        let req = match &self.key {
            Some(k) => req.bearer_auth(k),
            None => req,
        };
        let r = req.send().await.ok()?;
        if !r.status().is_success() {
            return None;
        }
        r.json().await.ok()
    }

    async fn get(&self, path: &str) -> Option<Value> {
        self.send(self.http.get(format!("{}{path}", self.base)))
            .await
    }

    async fn llamacpp(&self, model: &str) -> (Option<usize>, Option<usize>) {
        let mut found = (None, None);
        for path in ["/models", "/v1/models"] {
            if let Some(v) = self.get(path).await {
                let (n, max) = llamacpp_list(&v, model);
                found = (found.0.or(n), found.1.or(max));
                if found.0.is_some() {
                    return found;
                }
            }
        }
        // The server's own settings. With several models it is asked without loading this one.
        let q: String = url::form_urlencoded::byte_serialize(model.as_bytes()).collect();
        for path in [
            format!("/props?model={q}&autoload=false"),
            "/props".to_string(),
        ] {
            if let Some(v) = self.get(&path).await {
                if let Some(n) = num(&v["default_generation_settings"]["n_ctx"]) {
                    return (Some(n), found.1);
                }
            }
        }
        found
    }

    async fn ollama(&self, model: &str, load: bool) -> (Option<usize>, Option<usize>) {
        let show = self
            .send(
                self.http
                    .post(format!("{}/api/show", self.base))
                    .json(&json!({ "model": model })),
            )
            .await;
        let (set, max) = show.as_ref().map(ollama_show).unwrap_or_default();
        let ps = |v: Option<Value>| v.and_then(|v| ollama_loaded(&v, model));
        let mut n = ps(self.get("/api/ps").await);
        if n.is_none() && set.is_none() && load && show.is_some() {
            // Its size depends on this computer's memory and is only known once loaded. It is
            // about to be loaded anyway for the answer.
            let _ = self
                .http
                .post(format!("{}/api/generate", self.base))
                .timeout(Duration::from_secs(120))
                .json(&json!({ "model": model }))
                .send()
                .await;
            n = ps(self.get("/api/ps").await);
        }
        let n = n.or(set);
        (n.map(|n| max.map_or(n, |m| n.min(m))), max)
    }

    async fn lmstudio(&self, model: &str) -> (Option<usize>, Option<usize>) {
        let mut max = None;
        for path in ["/api/v1/models", "/api/v0/models"] {
            if let Some(v) = self.get(path).await {
                let (n, m) = lmstudio_list(&v, model);
                max = max.or(m);
                if n.is_some() {
                    return (n, max);
                }
            }
        }
        (None, max)
    }
}

/// The window of a model. `manual` wins; a cloud model has none to worry about; a local one is
/// asked to its server. `load` allows loading an Ollama model to find out (right before using it).
pub async fn window(
    cfg: &ProviderConfig,
    key: Option<String>,
    model: &str,
    manual: Option<usize>,
    load: bool,
) -> Window {
    let id = format!("{}|{model}", cfg.id);
    let limit = learnt()
        .lock()
        .unwrap()
        .get(&id)
        .filter(|(at, _)| at.elapsed() < LEARNT_FOR)
        .map(|(_, n)| *n);
    let manual = manual.map(|n| n.clamp(*MANUAL.start(), *MANUAL.end()));
    if !is_local(cfg) {
        return match manual.or(limit) {
            Some(n) => Window {
                tokens: Some(n),
                source: if manual.is_some() {
                    Source::Manual
                } else {
                    Source::Measured
                },
                max: None,
            },
            None => Window::CLOUD,
        };
    }
    let cached = remembered().lock().unwrap().get(&id).copied();
    let (n, max) = match cached {
        Some((at, n, max))
            if at.elapsed()
                < if n.is_some() {
                    KNOWN_FOR
                } else if load {
                    Duration::ZERO
                } else {
                    UNKNOWN_FOR
                } =>
        {
            (n, max)
        }
        _ => {
            let (n, max) = match Asker::new(cfg, key) {
                None => (None, None),
                Some(a) => match cfg.kind {
                    ProviderKind::Ollama => a.ollama(model, load && manual.is_none()).await,
                    ProviderKind::Lmstudio => a.lmstudio(model).await,
                    _ => a.llamacpp(model).await,
                },
            };
            remembered()
                .lock()
                .unwrap()
                .insert(id, (Instant::now(), n, max));
            (n, max)
        }
    };
    if let Some(tokens) = manual {
        return Window {
            tokens: Some(tokens),
            source: Source::Manual,
            max,
        };
    }
    // An error is the last word: the server refused more than that.
    match (n, limit) {
        (None, None) => Window {
            tokens: Some(max.map_or(ASSUMED, |m| m.min(ASSUMED))),
            source: Source::Assumed,
            max,
        },
        (n, limit) => Window {
            tokens: n.into_iter().chain(limit).min(),
            source: Source::Measured,
            max,
        },
    }
}

// ---------- what fits ----------

/// The sizes an agent works with, in characters unless it says otherwise.
#[derive(Debug, Clone, PartialEq)]
pub struct Budget {
    /// The window in tokens, when requests have to be fitted into one.
    pub window: Option<usize>,
    /// Past this many tokens of conversation the older part is shortened or summarized…
    pub compact: usize,
    /// …keeping this many of the newest messages as they are.
    pub keep: usize,
    /// A tool result longer than this goes to a file, and the model gets its start.
    pub spill: usize,
    pub spill_head: usize,
    /// The longest tool result.
    pub output: usize,
    /// A shared file's text shown in the message itself.
    pub inline: usize,
    /// One page of `web_fetch` and `read_attachment`.
    pub page: usize,
    /// Too small for the long instructions.
    pub short_prompt: bool,
    /// Past this many tokens, the tools of connected apps are looked up when they are needed.
    pub app_tools: usize,
}

/// The conversation a model on this computer gets, however big its window: reading and answering
/// get slower with every token.
const LOCAL_CONVERSATION: usize = 16_000;
/// The one a CLI gets: it reads all of it again on every message.
const CLI_CONVERSATION: usize = 15_000;

/// Characters per token, on the low side: code and Spanish take more tokens than English prose.
const CHARS: usize = 3;

impl Budget {
    /// What OpenCue uses when the window is not a concern.
    pub const NORMAL: Budget = Budget {
        window: None,
        compact: 30_000,
        keep: 14,
        spill: 12_000,
        spill_head: 3_000,
        output: 30_000,
        inline: 40_000,
        page: 12_000,
        short_prompt: false,
        app_tools: 12_000,
    };

    pub fn for_cli() -> Budget {
        Budget {
            compact: CLI_CONVERSATION,
            ..Budget::NORMAL
        }
    }

    pub fn for_window(w: &Window, local: bool) -> Budget {
        let n = Budget::NORMAL;
        let Some(tokens) = w.tokens else { return n };
        let chars = tokens * CHARS;
        let part = |percent: usize, most: usize| (chars * percent / 100).min(most).max(300);
        Budget {
            window: Some(tokens),
            // Set by hand, a bigger window also means summarizing later.
            compact: match (w.source, local) {
                (Source::Manual, _) => tokens,
                (_, true) => LOCAL_CONVERSATION,
                (_, false) => n.compact,
            },
            keep: match tokens {
                0..=8_191 => 4,
                8_192..=32_767 => 8,
                _ => n.keep,
            },
            spill: part(12, n.spill),
            spill_head: part(6, n.spill_head),
            output: part(18, n.output),
            inline: part(18, n.inline),
            page: part(12, n.page).max(500),
            short_prompt: tokens < 16_384,
            app_tools: if local {
                (tokens / 6).min(6_000)
            } else {
                n.app_tools
            },
        }
    }

    /// How much conversation fits, in tokens, next to `fixed` tokens of instructions and tools.
    /// It stays under what [`fit`] would cut, so requests keep starting the same way.
    pub fn conversation(&self, fixed: usize) -> usize {
        match self.window {
            None => self.compact,
            Some(w) => (w * 65 / 100)
                .saturating_sub(fixed.min(room_in(w) * 70 / 100))
                .max(w / 5)
                .min(self.compact),
        }
    }
}

/// A rough count, on the high side.
pub fn tokens(text: &str) -> usize {
    text.chars().count().div_ceil(CHARS) + 4
}

fn size(m: &ChatMessage) -> usize {
    tokens(&m.content)
        + m.images.len() * 1_000
        + m.tool_calls
            .iter()
            .map(|c| tokens(&c.name) + tokens(&c.arguments.to_string()))
            .sum::<usize>()
}

/// About how many tokens a conversation takes.
pub fn conversation_tokens(messages: &[ChatMessage]) -> usize {
    messages.iter().map(size).sum()
}

/// An old tool result in short: enough to know what it was.
pub fn shorten(result: &str) -> String {
    let total = result.chars().count();
    if total <= SHORT_RESULT {
        return result.to_string();
    }
    let head: String = result.chars().take(500).collect();
    let end: String = result.chars().skip(total - 150).collect();
    format!("{head}\n…[{} characters left out to save room: use the tool again if you need them]…\n{end}", total - 650)
}

/// Tool results up to this many characters are never shortened.
pub const SHORT_RESULT: usize = 900;

pub(crate) fn tool_size(t: &ToolSpec) -> usize {
    tokens(&t.name) + tokens(&t.description) + tokens(&t.parameters.to_string())
}

/// Which tools matter most when not all of them fit (lower first).
fn rank(name: &str) -> u8 {
    use crate::tools::*;
    match name {
        WEB_SEARCH | READ_ATTACHMENT | FIND_TOOLS | USE_TOOL => 0,
        WEB_FETCH | BROWSER_OPEN | BROWSER_SNAPSHOT => 1,
        BROWSER_CLICK | BROWSER_TYPE | BROWSER_CREDENTIALS | RUN_COMMAND | READ_FILE => 2,
        REMEMBER | WRITE_FILE | BROWSER_READ | BROWSER_SCROLL | BROWSER_UPLOAD
        | CREATE_ARTIFACT => 3,
        ASK_USER | READ_EMAILS | SEND_EMAIL | USE_SKILL | BROWSER_PRESS | BROWSER_WAIT => 4,
        SEND_TO_AGENT | LIST_FILES | SHARE_FILE | SEARCH_INBOX | CREATE_AUTOMATION | RECALL => 5,
        UPDATE_PLAN
        | RESEARCH
        | FORGET
        | UPDATE_INSTRUCTIONS
        | UPDATE_SOUL
        | SAVE_SKILL
        | READ_ARTIFACT
        | BROWSER_TABS
        | BROWSER_SCREENSHOT
        | BROWSER_CLOSE
        | READ_DASHBOARD
        | UPDATE_DASHBOARD
        | UPDATE_DASHBOARD_DATA
        | BRAIN_SAVE
        | BRAIN_READ => 7,
        // The apps the user connected.
        _ => 6,
    }
}

fn first_sentence(s: &str, max: usize) -> String {
    let s = s.trim();
    let end = s.find(". ").map_or(s.len(), |i| i + 1);
    s[..end].chars().take(max).collect()
}

/// Shorter words for a tool: the first sentence of each description.
fn terse(t: &ToolSpec) -> ToolSpec {
    fn trim(v: &mut Value) {
        match v {
            Value::Object(o) => {
                for (k, v) in o.iter_mut() {
                    match v {
                        Value::String(s) if k == "description" => *s = first_sentence(s, 90),
                        _ => trim(v),
                    }
                }
            }
            Value::Array(a) => a.iter_mut().for_each(trim),
            _ => {}
        }
    }
    let mut parameters = t.parameters.clone();
    trim(&mut parameters);
    ToolSpec {
        name: t.name.clone(),
        // An artifact's formats are in its description: without them it can't be used well.
        description: first_sentence(
            &t.description,
            if t.name == crate::tools::CREATE_ARTIFACT {
                300
            } else {
                160
            },
        ),
        parameters,
    }
}

/// The tools that fit in `budget` tokens: all of them if possible, then with shorter
/// descriptions, then the ones that matter most.
pub fn fit_tools(tools: &[ToolSpec], budget: usize) -> Vec<ToolSpec> {
    if tools.iter().map(tool_size).sum::<usize>() <= budget {
        return tools.to_vec();
    }
    let short: Vec<ToolSpec> = tools.iter().map(terse).collect();
    let mut order: Vec<usize> = (0..short.len()).collect();
    order.sort_by_key(|i| (rank(&short[*i].name), *i));
    let mut left = budget;
    let mut kept: Vec<usize> = order
        .into_iter()
        .filter(|i| {
            let n = tool_size(&short[*i]);
            let fits = n <= left;
            if fits {
                left -= n;
            }
            fits
        })
        .collect();
    kept.sort_unstable();
    kept.into_iter().map(|i| short[i].clone()).collect()
}

/// Cuts the middle out of a text, keeping its start and its end.
fn squeeze(s: &str, max_tokens: usize) -> String {
    let max = max_tokens.saturating_sub(16) * CHARS;
    let total = s.chars().count();
    if total <= max {
        return s.to_string();
    }
    let tail = max / 4;
    let head: String = s.chars().take(max - tail).collect();
    let end: String = s.chars().skip(total - tail).collect();
    format!("{head}\n…[shortened to fit]…\n{end}")
}

/// What a request can take of a window, leaving some for the answer.
pub(crate) fn room_in(window: usize) -> usize {
    window - (window / 4).clamp(256, 4_096).min(window / 2)
}

/// About how many tokens a request takes.
pub fn request_tokens(system: &str, messages: &[ChatMessage], tools: &[ToolSpec]) -> usize {
    tokens(system)
        + messages.iter().map(size).sum::<usize>()
        + tools.iter().map(tool_size).sum::<usize>()
}

/// The window to aim for after a server refused a request of about `sent` tokens, made for
/// `window`, saying that it takes `limit` (when it does).
pub fn after_refusal(window: Option<usize>, sent: usize, limit: Option<usize>) -> usize {
    match limit {
        // It should have fitted: this model's tokens are shorter than was thought.
        Some(n) if sent <= room_in(n) => sent.min(n) * 7 / 10,
        Some(n) => n,
        None => window.unwrap_or(sent).min(sent.max(1)) * 7 / 10,
    }
    .max(512)
}

/// Fit a whole request in a window, leaving room for the answer. What goes first: long results of
/// older steps, then the oldest messages, then the middle of whatever is still too long. The last
/// message of the user always stays.
pub fn fit(
    window: usize,
    system: &mut String,
    messages: &mut Vec<ChatMessage>,
    tools: &mut Vec<ToolSpec>,
) {
    let room = room_in(window);
    if request_tokens(system, messages, tools) <= room {
        return;
    }
    *tools = fit_tools(tools, room * 35 / 100);
    *system = squeeze(system, room * 35 / 100);
    let left = room
        .saturating_sub(tokens(system))
        .saturating_sub(tools.iter().map(tool_size).sum());
    let over = |m: &[ChatMessage]| m.iter().map(size).sum::<usize>() > left;

    // Older steps in short.
    let recent = messages.len().saturating_sub(2);
    let mut i = 0;
    while over(messages) && i < recent {
        messages[i].images.clear();
        messages[i].content = squeeze(&messages[i].content, (left / 12).max(80));
        i += 1;
    }
    // The oldest messages out, up to the last thing the user said.
    let is_user = |m: &ChatMessage| m.role == ChatRole::User;
    while over(messages) {
        let last = messages.iter().rposition(is_user).unwrap_or(0);
        if last == 0 {
            break;
        }
        // A whole exchange at a time, so the conversation still starts with the user.
        let next = messages[1..]
            .iter()
            .position(is_user)
            .map_or(last, |p| p + 1);
        messages.drain(..next.min(last).max(1));
    }
    // Then the oldest steps of the work in progress, each call with its results.
    while over(messages) {
        let first = messages.iter().position(|m| m.role == ChatRole::Assistant);
        let second = first.and_then(|f| {
            messages[f + 1..]
                .iter()
                .position(|m| m.role == ChatRole::Assistant)
                .map(|p| f + 1 + p)
        });
        match (first, second) {
            (Some(f), Some(s)) => drop(messages.drain(f..s)),
            _ => break,
        }
    }
    // What is left is needed: cut the middle of the longest.
    for _ in 0..24 {
        if !over(messages) {
            break;
        }
        let Some(m) = messages
            .iter_mut()
            .max_by_key(|m| tokens(&m.content))
            .filter(|m| tokens(&m.content) > 60)
        else {
            break;
        };
        m.content = squeeze(&m.content, tokens(&m.content) * 2 / 3);
    }
    if over(messages) {
        messages.iter_mut().for_each(|m| m.images.clear());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ToolCall;

    #[test]
    fn reads_what_each_server_says() {
        let v = json!({"data":[
            {"id":"a","context_length":8192,"meta":{"n_ctx_train":131072}},
            {"id":"b","status":{"args":["llama-server","--ctx-size","16384","-np","2"]}},
            {"id":"c","status":{"args":["llama-server","-c","0"]},"meta":{"n_ctx_train":4096}},
            {"id":"d","max_model_len":32768}]});
        assert_eq!(llamacpp_list(&v, "a"), (Some(8192), Some(131072)));
        assert_eq!(llamacpp_list(&v, "b"), (Some(8192), None));
        assert_eq!(llamacpp_list(&v, "c"), (None, Some(4096)));
        assert_eq!(llamacpp_list(&v, "d"), (Some(32768), None));
        assert_eq!(llamacpp_list(&v, "zz"), (None, None));
        let ps = json!({"models":[{"name":"qwen3:latest","context_length":4096}]});
        assert_eq!(ollama_loaded(&ps, "qwen3"), Some(4096));
        assert_eq!(ollama_loaded(&ps, "other"), None);
        let show = json!({"parameters":"stop \"x\"\nnum_ctx                        8192","model_info":{"qwen3.context_length":40960}});
        assert_eq!(ollama_show(&show), (Some(8192), Some(40960)));
        let lm = json!({"models":[{"key":"google/gemma","max_context_length":131072,
            "loaded_instances":[{"id":"google/gemma","config":{"context_length":4096}}]},
            {"key":"idle","max_context_length":32768,"loaded_instances":[]}]});
        assert_eq!(
            lmstudio_list(&lm, "google/gemma"),
            (Some(4096), Some(131072))
        );
        assert_eq!(lmstudio_list(&lm, "idle"), (None, Some(32768)));
    }

    #[test]
    fn learns_the_limit_from_an_error() {
        let llama = r#"provider returned 400: the request exceeds the available context size, try increasing it {"n_prompt_tokens":9000,"n_ctx":4096}"#;
        assert_eq!(overflow(llama), Some(Some(4096)));
        assert_eq!(
            overflow(
                "This model's maximum context length is 8,192 tokens. However you requested 9000"
            ),
            Some(Some(8192))
        );
        assert_eq!(
            overflow("request (9000 tokens) exceeds the available context size (4096 tokens)"),
            Some(Some(4096))
        );
        assert_eq!(
            overflow("prompt too long; exceeded max context length"),
            Some(None)
        );
        assert_eq!(overflow("invalid api key"), None);
        assert_eq!(overflow("rate limit exceeded"), None);
    }

    #[test]
    fn cloud_keeps_the_usual_sizes_and_small_windows_shrink() {
        assert_eq!(Budget::for_window(&Window::CLOUD, false), Budget::NORMAL);
        let w = |n, source| Window {
            tokens: Some(n),
            source,
            max: None,
        };
        let b = Budget::for_window(&w(4096, Source::Measured), true);
        assert!(b.conversation(3_000) < 1_000 && b.output < 2_500 && b.short_prompt && b.keep == 4);
        let big = Budget::for_window(&w(262_144, Source::Measured), true);
        assert_eq!((big.conversation(5_000), big.output), (16_000, 30_000));
        let set = Budget::for_window(&w(1_000_000, Source::Manual), false);
        assert!(set.conversation(5_000) > 600_000);
        // What is kept of the conversation always fits without cutting the request.
        for n in [8_192, 16_384, 32_768] {
            let b = Budget::for_window(&w(n, Source::Measured), true);
            assert!(b.conversation(5_000) + 5_000.min(room_in(n) * 70 / 100) <= room_in(n));
        }
    }

    fn tool(name: &str, words: usize) -> ToolSpec {
        ToolSpec {
            name: name.into(),
            description: format!("Does it. {}", "word ".repeat(words)),
            parameters: json!({"type":"object","properties":{"q":{"type":"string","description":"One. Two two two."}}}),
        }
    }

    #[test]
    fn a_first_message_fits_in_a_small_window() {
        let mut system = "rules ".repeat(6_000);
        system.push_str("Today is Monday.");
        let mut tools: Vec<ToolSpec> = [
            "update_soul",
            "web_search",
            "github__create_issue",
            "remember",
        ]
        .iter()
        .map(|n| tool(n, 400))
        .collect();
        for i in 0..40 {
            tools.push(tool(&format!("app__tool_{i}"), 100));
        }
        let mut messages = vec![ChatMessage::user("Hola, ¿me ayudás?")];
        fit(4096, &mut system, &mut messages, &mut tools);
        let used = tokens(&system)
            + messages.iter().map(size).sum::<usize>()
            + tools.iter().map(tool_size).sum::<usize>();
        assert!(used <= 4096 * 3 / 4, "{used}");
        assert_eq!(messages[0].content, "Hola, ¿me ayudás?");
        assert!(tools.iter().any(|t| t.name == "web_search"));
        assert!(system.ends_with("Today is Monday."));
    }

    #[test]
    fn long_work_drops_the_oldest_steps_and_keeps_calls_with_their_results() {
        let mut system = "s".to_string();
        let mut messages = vec![
            ChatMessage::user("old"),
            ChatMessage::assistant("old answer ".repeat(300), vec![]),
            ChatMessage::user("the task"),
        ];
        for i in 0..12 {
            let id = format!("c{i}");
            messages.push(ChatMessage::assistant(
                "",
                vec![ToolCall {
                    id: id.clone(),
                    name: "web_fetch".into(),
                    arguments: json!({"url": "https://example.com"}),
                }],
            ));
            messages.push(ChatMessage::tool(&id, "text ".repeat(700)));
        }
        fit(4096, &mut system, &mut messages, &mut vec![]);
        assert!(messages.iter().map(size).sum::<usize>() <= 3072);
        assert_eq!(messages[0].content, "the task");
        assert_eq!(
            messages.last().unwrap().tool_call_id.as_deref(),
            Some("c11")
        );
        for (i, m) in messages.iter().enumerate() {
            if m.role == ChatRole::Tool {
                assert!(messages[i - 1]
                    .tool_calls
                    .iter()
                    .any(|c| Some(&c.id) == m.tool_call_id.as_ref()));
            }
        }
    }

    #[test]
    fn one_huge_message_is_cut_and_nothing_changes_when_it_fits() {
        let (mut s, mut m, mut t) = (
            "s".to_string(),
            vec![ChatMessage::user("x".repeat(90_000))],
            vec![],
        );
        fit(4096, &mut s, &mut m, &mut t);
        assert!(size(&m[0]) <= 3072 && m[0].content.contains("shortened"));
        let before = vec![ChatMessage::user("hi")];
        let mut m = before.clone();
        fit(4096, &mut s, &mut m, &mut t);
        assert_eq!(m[0].content, before[0].content);
    }

    #[test]
    fn only_servers_of_this_network_are_local() {
        let cfg = |kind, url: Option<&str>| ProviderConfig {
            id: "p".into(),
            kind,
            name: "x".into(),
            base_url: url.map(str::to_string),
            default_model: None,
            enabled: true,
            has_key: false,
        };
        assert!(is_local(&cfg(ProviderKind::Ollama, None)));
        assert!(is_local(&cfg(
            ProviderKind::OpenaiCompatible,
            Some("http://127.0.0.1:8000/v1")
        )));
        assert!(!is_local(&cfg(
            ProviderKind::OpenaiCompatible,
            Some("https://api.example.com/v1")
        )));
        assert!(!is_local(&cfg(ProviderKind::Openai, None)));
    }

    #[test]
    fn a_refused_request_is_made_smaller() {
        assert_eq!(after_refusal(Some(32_768), 20_000, Some(8_192)), 8_192);
        // The estimate said that it fitted, and it didn't.
        assert_eq!(after_refusal(Some(32_768), 3_000, Some(4_096)), 2_100);
        assert_eq!(after_refusal(None, 100_000, None), 70_000);
    }
}
