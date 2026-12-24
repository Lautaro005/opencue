//! The built-in browser pane: a second webview inside the main window, placed by the UI over the
//! Computer panel's Browser tab and driven by the agent's browser tools through small scripts.
//! Its cookies and storage are kept apart from the app's own and from the user's browsers.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
use opencue_core::browser::{checked_url, BrowserHost, BrowserReply, FormFields};
use serde_json::{json, Value};
use tauri::webview::{NewWindowResponse, PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, Webview, WebviewUrl};

use crate::browser_private::Private;

/// Where a page is born: off screen to the left, but never above the window. WebKit makes room in a
/// page for the part of the title bar over it, and counts everything above the window as title bar:
/// a page born at y = -10000 could keep a 10,000 px margin after being moved into its box.
const BIRTHPLACE: LogicalPosition<f64> = LogicalPosition {
    x: -10000.0,
    y: 200.0,
};

const LABEL: &str = "browser";

/// What runs inside the pages (see the file).
const PAGE_JS: &str = include_str!("browser_page.js");
/// Text shown with a snapshot, and per call of `browser_read`.
const SNAPSHOT_TEXT: usize = 6_000;
const READ_TEXT: usize = 12_000;
/// Elements listed per snapshot.
const SNAPSHOT_ELEMENTS: usize = 150;
/// Tabs one agent may have: pages can open tabs of their own.
const MAX_TABS: usize = 12;
/// A file goes into the page in pieces of this size.
const CHUNK: usize = 750_000;

#[derive(Default, Clone, Copy)]
struct Bounds {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    known: bool,
}

/// What one tab is doing, and the address and title it showed last (so the tab strip can name
/// tabs that are out of sight).
#[derive(Default)]
struct Page {
    loading: AtomicBool,
    loads: AtomicU64,
    last: Mutex<(String, String)>,
}

/// One agent's tabs.
#[derive(Default)]
struct Tabs {
    ids: Vec<u32>,
    active: u32,
    next: u32,
}

/// A tab as the UI's strip shows it.
#[derive(serde::Serialize)]
pub struct TabInfo {
    pub id: u32,
    pub url: String,
    pub title: String,
    pub active: bool,
}

/// Every agent has its own tabs, and every tab its own webview (own page; the cookies and
/// storage are shared by the agent's tabs and kept from everyone else's). The UI shows one at a
/// time: the active tab of the agent whose Computer panel is open.
pub struct TauriBrowser {
    app: AppHandle,
    /// Itself, for what happens later (a page opening a new tab).
    me: Weak<TauriBrowser>,
    /// Take pages from this computer too. Only the check that runs against a local server does.
    #[doc(hidden)]
    pub local_frames: AtomicBool,
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    data_dir: std::path::PathBuf,
    bounds: Mutex<Bounds>,
    /// The agent whose page is on screen right now.
    shown: Mutex<Option<String>>,
    /// The window the page is shown in: the main one, or a floating Computer window.
    win: Mutex<String>,
    pages: Mutex<HashMap<String, Arc<Page>>>,
    tabs: Mutex<HashMap<String, Tabs>>,
    /// What each agent's user filled in through a form, to keep it from the agent. Only in memory.
    private: Mutex<HashMap<String, Private>>,
}

/// The agent's name as it appears in webview labels and profile folders.
fn slug(agent_id: &str) -> String {
    agent_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn label(agent_id: &str, tab: u32) -> String {
    format!("{LABEL}-{}-{tab}", slug(agent_id))
}

/// A stable 16-byte name for an agent's storage (macOS keys it by an identifier).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn store_id(agent_id: &str) -> [u8; 16] {
    let mut out = [0u8; 16];
    for (half, seed) in [0xcbf29ce484222325u64, 0x84222325cbf29ce4u64]
        .into_iter()
        .enumerate()
    {
        let mut h = seed;
        for b in agent_id.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        out[half * 8..half * 8 + 8].copy_from_slice(&h.to_le_bytes());
    }
    out
}

impl TauriBrowser {
    pub fn new(app: AppHandle, data_dir: std::path::PathBuf) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            app,
            me: me.clone(),
            local_frames: AtomicBool::new(false),
            data_dir,
            bounds: Mutex::new(Bounds::default()),
            shown: Mutex::new(None),
            win: Mutex::new("main".into()),
            pages: Mutex::new(HashMap::new()),
            tabs: Mutex::new(HashMap::new()),
            private: Mutex::new(HashMap::new()),
        })
    }

    fn page(&self, agent_id: &str, tab: u32) -> Arc<Page> {
        self.pages
            .lock()
            .unwrap()
            .entry(label(agent_id, tab))
            .or_default()
            .clone()
    }

    /// The tab the agent is looking at, if it has any.
    fn active(&self, agent_id: &str) -> Option<u32> {
        let tabs = self.tabs.lock().unwrap();
        tabs.get(agent_id)
            .filter(|t| t.ids.contains(&t.active))
            .map(|t| t.active)
    }

    fn webview(&self, agent_id: &str) -> Option<Webview> {
        let tab = self.active(agent_id)?;
        self.app.get_webview(&label(agent_id, tab))
    }

    fn is_shown(&self, agent_id: &str) -> bool {
        self.shown.lock().unwrap().as_deref() == Some(agent_id)
    }

    /// A new tab (and its webview), born out of sight: it only appears when the UI has placed it,
    /// so it never flashes over the app while the panel opens. It becomes the active tab.
    fn open_tab(&self, agent_id: &str, url: &str) -> anyhow::Result<(u32, Webview)> {
        let open = self
            .tabs
            .lock()
            .unwrap()
            .get(agent_id)
            .map_or(0, |t| t.ids.len());
        anyhow::ensure!(
            open < MAX_TABS,
            "there are already {MAX_TABS} tabs open: close one first"
        );
        let win_label = self.win.lock().unwrap().clone();
        let window = self
            .app
            .get_window(&win_label)
            .or_else(|| self.app.get_window("main"))
            .ok_or_else(|| anyhow::anyhow!("the app window is not open"))?;
        let url: url::Url = url.parse()?;
        let tab = {
            let mut all = self.tabs.lock().unwrap();
            let t = all.entry(agent_id.to_string()).or_default();
            t.next += 1;
            t.next
        };
        let page = self.page(agent_id, tab);
        let loaded = page.clone();
        let mut builder = WebviewBuilder::new(label(agent_id, tab), WebviewUrl::External(url))
            .on_page_load(move |view, payload| match payload.event() {
                PageLoadEvent::Started => page.loading.store(true, Ordering::SeqCst),
                PageLoadEvent::Finished => {
                    page.loading.store(false, Ordering::SeqCst);
                    page.loads.fetch_add(1, Ordering::SeqCst);
                    let page = loaded.clone();
                    let _ = view.eval_with_callback(
                        "JSON.stringify([location.href, document.title])".to_string(),
                        move |out| {
                            let raw = serde_json::from_str::<String>(&out).unwrap_or(out);
                            if let Ok(pair) = serde_json::from_str::<(String, String)>(&raw) {
                                *page.last.lock().unwrap() = pair;
                            }
                        },
                    );
                }
            });
        // A page can't take the browser to this computer or its network either (a link, a redirect
        // or a frame): the same rule as for opening an address.
        let me = self.me.clone();
        builder = builder.on_navigation(move |url| {
            !matches!(url.scheme(), "http" | "https")
                || checked_url(url.as_str()).is_ok()
                || me
                    .upgrade()
                    .is_some_and(|me| me.local_frames.load(Ordering::SeqCst))
        });
        // A link or script that wants a new window gets a new tab here instead.
        let (me, agent) = (self.me.clone(), agent_id.to_string());
        builder = builder.on_new_window(move |url, _| {
            if let Some(me) = me.upgrade() {
                let agent = agent.clone();
                tauri::async_runtime::spawn(async move { me.popup(&agent, &url) });
            }
            NewWindowResponse::Deny
        });
        #[cfg(target_os = "macos")]
        {
            builder = builder.data_store_identifier(store_id(agent_id));
        }
        #[cfg(not(target_os = "macos"))]
        {
            // Tabs of one agent share its profile folder.
            let dir = self.data_dir.join(format!("{LABEL}-{}", slug(agent_id)));
            let _ = std::fs::create_dir_all(&dir);
            builder = builder.data_directory(dir);
        }
        let b = *self.bounds.lock().unwrap();
        let on_screen = b.known && self.is_shown(agent_id);
        // Hide whatever else this agent had on screen: the new tab takes its place.
        let others: Vec<u32> = self
            .tabs
            .lock()
            .unwrap()
            .get(agent_id)
            .map(|t| t.ids.clone())
            .unwrap_or_default();
        for o in others {
            if let Some(v) = self.app.get_webview(&label(agent_id, o)) {
                let _ = v.hide();
            }
        }
        // Always born off screen and hidden: it appears only once `apply` has put it inside the box
        // the UI drew.
        let size = if on_screen {
            LogicalSize::new(b.w.max(1.0), b.h.max(1.0))
        } else {
            LogicalSize::new(900.0, 600.0)
        };
        let view = window.add_child(builder, BIRTHPLACE, size)?;
        let _ = view.hide();
        if on_screen {
            self.apply(&view, b.x, b.y, b.w, b.h);
            let _ = view.show();
        }
        let mut all = self.tabs.lock().unwrap();
        let t = all.entry(agent_id.to_string()).or_default();
        t.ids.push(tab);
        t.active = tab;
        Ok((tab, view))
    }

    /// A page asked for a new window: open it as a tab, if it is a web page and there is room.
    fn popup(&self, agent_id: &str, url: &url::Url) {
        if checked_url(url.as_str()).is_err() && !self.local_frames.load(Ordering::SeqCst) {
            return;
        }
        if let Err(e) = self.open_tab(agent_id, url.as_str()) {
            tracing::warn!("new tab: {e:#}");
        }
    }

    /// The agent's current page, opening a first tab if it has none.
    fn ensure(&self, agent_id: &str, url: &str) -> anyhow::Result<Webview> {
        if let Some(w) = self.webview(agent_id) {
            return Ok(w);
        }
        Ok(self.open_tab(agent_id, url)?.1)
    }

    /// Show this agent's active tab at these coordinates of `win` (the window the UI is in), and
    /// hide everything else. A page shown in another window moves over to this one.
    pub fn place(&self, win: &str, agent_id: &str, x: f64, y: f64, w: f64, h: f64) {
        *self.bounds.lock().unwrap() = Bounds {
            x,
            y,
            w,
            h,
            known: true,
        };
        *self.shown.lock().unwrap() = Some(agent_id.to_string());
        *self.win.lock().unwrap() = win.to_string();
        let mine = self
            .active(agent_id)
            .map(|t| label(agent_id, t))
            .unwrap_or_default();
        for (l, v) in self.app.webviews() {
            if l.starts_with(LABEL) && l != mine {
                let _ = v.hide();
            }
        }
        if let Some(v) = self.webview(agent_id) {
            if v.window().label() != win {
                if let Some(target) = self.app.get_window(win) {
                    let _ = v.reparent(&target);
                }
            }
            self.apply(&v, x, y, w, h);
            let _ = v.show();
        }
    }

    /// Put the page at these coordinates of the window the UI is in (CSS pixels from the top left of
    /// the app's own page).
    fn apply(&self, v: &Webview, x: f64, y: f64, w: f64, h: f64) {
        #[cfg(target_os = "macos")]
        {
            // The page becomes a view *inside* the app's own page, so both move together. That view
            // starts under the title bar while its page starts below it: `attach` counts that.
            let win = self.win.lock().unwrap().clone();
            if let Some(ui) = self.app.get_webview(&win) {
                crate::native::attach(v, &ui, x, y, w.max(1.0), h.max(1.0));
                return;
            }
        }
        let _ = v.set_position(LogicalPosition::new(x, y));
        let _ = v.set_size(LogicalSize::new(w.max(1.0), h.max(1.0)));
    }

    /// Hide the page when `win` is the window showing it (another window's panel closing must not
    /// take it away).
    pub fn hide(&self, win: &str) {
        if *self.win.lock().unwrap() != win {
            return;
        }
        *self.shown.lock().unwrap() = None;
        for (l, v) in self.app.webviews() {
            if l.starts_with(LABEL) {
                let _ = v.hide();
            }
        }
    }

    pub fn clear(&self, agent_id: &str) -> anyhow::Result<()> {
        if let Some(v) = self.webview(agent_id) {
            v.clear_all_browsing_data()?;
        }
        Ok(())
    }

    /// The agent's tabs, with the address and title each last showed.
    pub async fn tabs(&self, agent_id: &str) -> Vec<TabInfo> {
        // Refresh the visible one; the others keep what they showed when they were left.
        if let Some(active) = self.active(agent_id) {
            let (url, title) = self.state(agent_id).await;
            if !url.is_empty() {
                *self.page(agent_id, active).last.lock().unwrap() = (url, title);
            }
        }
        let (ids, active) = {
            let all = self.tabs.lock().unwrap();
            match all.get(agent_id) {
                Some(t) => (t.ids.clone(), t.active),
                None => return vec![],
            }
        };
        ids.into_iter()
            .map(|id| {
                let (url, title) = self.page(agent_id, id).last.lock().unwrap().clone();
                TabInfo {
                    id,
                    url,
                    title,
                    active: id == active,
                }
            })
            .collect()
    }

    /// Open a new tab (blank, or on an address) and make it the current one.
    pub fn new_tab(&self, agent_id: &str, url: Option<String>) -> anyhow::Result<u32> {
        let target = match url.filter(|u| !u.trim().is_empty()) {
            Some(u) => checked_url(&u)?.to_string(),
            None => "about:blank".to_string(),
        };
        Ok(self.open_tab(agent_id, &target)?.0)
    }

    /// Bring a tab to the front.
    pub fn select_tab(&self, agent_id: &str, tab: u32) {
        {
            let mut all = self.tabs.lock().unwrap();
            match all.get_mut(agent_id) {
                Some(t) if t.ids.contains(&tab) => t.active = tab,
                _ => return,
            }
        }
        let b = *self.bounds.lock().unwrap();
        if b.known && self.is_shown(agent_id) {
            let win = self.win.lock().unwrap().clone();
            self.place(&win, agent_id, b.x, b.y, b.w, b.h);
        }
    }

    /// Close a tab; the one next to it takes over.
    pub fn close_tab(&self, agent_id: &str, tab: u32) {
        let next = {
            let mut all = self.tabs.lock().unwrap();
            let Some(t) = all.get_mut(agent_id) else {
                return;
            };
            let Some(pos) = t.ids.iter().position(|i| *i == tab) else {
                return;
            };
            t.ids.remove(pos);
            if t.active == tab {
                t.active = t
                    .ids
                    .get(pos.min(t.ids.len().saturating_sub(1)))
                    .copied()
                    .unwrap_or(0);
            }
            t.active
        };
        if let Some(v) = self.app.get_webview(&label(agent_id, tab)) {
            let _ = v.close();
        }
        self.pages.lock().unwrap().remove(&label(agent_id, tab));
        if next != 0 {
            self.select_tab(agent_id, next);
        }
    }

    /// Run a script in the page and read what it returns (a string).
    async fn eval(&self, view: &Webview, js: String) -> anyhow::Result<String> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let tx = Mutex::new(Some(tx));
        view.eval_with_callback(js, move |out| {
            if let Some(tx) = tx.lock().unwrap().take() {
                let _ = tx.send(out);
            }
        })?;
        let raw = tokio::time::timeout(Duration::from_secs(15), rx)
            .await
            .map_err(|_| anyhow::anyhow!("the page did not answer"))??;
        // The callback gets the result as JSON: a string comes back quoted.
        Ok(serde_json::from_str::<String>(&raw).unwrap_or(raw))
    }

    /// Wait for a page that started loading to finish (and for one to start, briefly).
    async fn settle(&self, agent_id: &str, after_click: bool) {
        let Some(tab) = self.active(agent_id) else {
            return;
        };
        let page = self.page(agent_id, tab);
        if after_click {
            tokio::time::sleep(Duration::from_millis(700)).await;
        }
        for _ in 0..60 {
            if !page.loading.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    /// What the toolbar shows: the current address and title.
    pub async fn state(&self, agent_id: &str) -> (String, String) {
        let Some(v) = self.webview(agent_id) else {
            return (String::new(), String::new());
        };
        let js = "JSON.stringify([location.href, document.title])".to_string();
        match self.eval(&v, js).await {
            Ok(s) => serde_json::from_str::<(String, String)>(&s).unwrap_or_default(),
            Err(_) => (String::new(), String::new()),
        }
    }

    /// Toolbar buttons: back, forward, reload or go to an address.
    pub async fn control(
        &self,
        agent_id: &str,
        action: &str,
        url: Option<String>,
    ) -> anyhow::Result<()> {
        match action {
            "go" => {
                let url = checked_url(&url.unwrap_or_default())?;
                match self.webview(agent_id) {
                    Some(v) => v.navigate(url)?,
                    None => {
                        self.ensure(agent_id, url.as_str())?;
                    }
                }
            }
            "back" | "forward" | "reload" => {
                let v = self
                    .webview(agent_id)
                    .ok_or_else(|| anyhow::anyhow!("no page is open"))?;
                let js = match action {
                    "back" => "history.back()",
                    "forward" => "history.forward()",
                    _ => "location.reload()",
                };
                v.eval(js)?;
            }
            _ => anyhow::bail!("unknown browser action"),
        }
        Ok(())
    }
}

/// Where a script runs: the page itself, or (on macOS) a frame of another site inside it.
enum Root {
    Page,
    #[cfg(target_os = "macos")]
    Frame(crate::native::Frame),
}

impl Root {
    fn address(&self) -> &str {
        match self {
            Root::Page => "",
            #[cfg(target_os = "macos")]
            Root::Frame(f) => &f.url,
        }
    }
}

/// What a page and its frames say, put together.
#[derive(Default)]
struct Reading {
    url: String,
    title: String,
    text: String,
    elements: Vec<String>,
    /// Frames of other sites that could not be read from here.
    unread: Vec<String>,
    above: u64,
    below: u64,
    cut: bool,
}

fn js_call(cmd: &str, args: &Value) -> String {
    // U+2028/9 are fine inside JSON but used to end lines in scripts.
    let args = args
        .to_string()
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    format!("{}(\"{cmd}\",{args})", PAGE_JS.trim_end())
}

/// A part of a long text, cut on characters: the part, and where the next one starts.
fn slice(text: &str, offset: usize, limit: usize) -> (String, Option<usize>) {
    let total = text.chars().count();
    let part: String = text.chars().skip(offset).take(limit).collect();
    let next = offset + limit;
    (part, (next < total).then_some(next))
}

/// The first place at or after `offset` where `what` appears, in characters (any case), with a
/// little of what comes before it.
fn find_in(text: &str, what: &str, offset: usize) -> Option<usize> {
    let (hay, needle): (Vec<char>, Vec<char>) = (
        text.chars().map(one_lower).collect(),
        what.trim().chars().map(one_lower).collect(),
    );
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    (offset..=hay.len() - needle.len())
        .find(|i| hay[*i..].starts_with(&needle))
        .map(|i| i.saturating_sub(200).max(offset))
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn one_lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

impl TauriBrowser {
    /// The page and every frame of another site that can be used from here.
    async fn roots(&self, view: &Webview) -> Vec<Root> {
        #[allow(unused_mut)]
        let mut out = vec![Root::Page];
        #[cfg(target_os = "macos")]
        {
            let local = self.local_frames.load(Ordering::SeqCst);
            for f in crate::native::frames(view).await {
                // The same rule as opening pages: nothing from this computer or its network.
                let ours = ["about:", "blob:", "data:"]
                    .iter()
                    .any(|s| f.url.starts_with(s));
                if ours || local || checked_url(&f.url).is_ok() {
                    out.push(Root::Frame(f));
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = view;
        out
    }

    async fn call(
        &self,
        view: &Webview,
        root: &Root,
        cmd: &str,
        args: &Value,
    ) -> anyhow::Result<Value> {
        let js = js_call(cmd, args);
        let raw = match root {
            Root::Page => self.eval(view, js).await?,
            #[cfg(target_os = "macos")]
            Root::Frame(f) => crate::native::eval_in_frame(view, f, js).await?,
        };
        serde_json::from_str(&raw).map_err(|_| anyhow::anyhow!("the page did not answer"))
    }

    /// Read the page with its frames, without anything the user filled in privately. Elements are
    /// numbered across all of them.
    async fn read(
        &self,
        view: &Webview,
        agent_id: &str,
        elements: bool,
    ) -> anyhow::Result<Reading> {
        let mut r = self.read_raw(view, elements).await?;
        let private = self.private(agent_id);
        if !private.is_empty() {
            for s in [&mut r.url, &mut r.title, &mut r.text] {
                *s = private.hide(s);
            }
            for e in &mut r.elements {
                *e = private.hide_listed(e);
            }
            for u in &mut r.unread {
                *u = private.hide(u);
            }
        }
        Ok(r)
    }

    fn private(&self, agent_id: &str) -> Private {
        self.private
            .lock()
            .unwrap()
            .get(agent_id)
            .cloned()
            .unwrap_or_default()
    }

    async fn read_raw(&self, view: &Webview, elements: bool) -> anyhow::Result<Reading> {
        let mut out = Reading::default();
        let mut read_urls: Vec<String> = vec![];
        for root in self.roots(view).await {
            let first = matches!(root, Root::Page);
            let args = json!({ "base": out.elements.len(), "elements": elements });
            let v = match self.call(view, &root, "read", &args).await {
                Ok(v) => v,
                Err(e) if first => return Err(e),
                Err(_) => continue,
            };
            if v["skip"].as_bool().unwrap_or(false) {
                continue;
            }
            let text = v["text"].as_str().unwrap_or_default();
            let list = v["elements"].as_array().cloned().unwrap_or_default();
            if first {
                out.url = v["url"].as_str().unwrap_or_default().to_string();
                out.title = v["title"].as_str().unwrap_or_default().to_string();
                out.above = v["above"].as_u64().unwrap_or(0);
                out.below = v["below"].as_u64().unwrap_or(0);
                out.text = text.to_string();
            } else {
                read_urls.push(root.address().to_string());
                if text.is_empty() && list.is_empty() {
                    continue;
                }
                out.text.push_str(&format!(
                    "\n\n[Frame {}]\n{text}",
                    root.address().chars().take(100).collect::<String>()
                ));
            }
            out.cut |= v["cut"].as_bool().unwrap_or(false);
            out.elements
                .extend(list.iter().filter_map(Value::as_str).map(str::to_string));
            for f in v["frames"].as_array().into_iter().flatten() {
                if let Some(f) = f.as_str() {
                    out.unread.push(f.to_string());
                }
            }
        }
        out.unread
            .retain(|u| !read_urls.contains(u) && checked_url(u).is_ok());
        out.unread.dedup();
        out.text = out.text.trim().to_string();
        Ok(out)
    }

    /// Try a command in the page and then in its frames, until one has what it is about.
    async fn act(&self, view: &Webview, cmd: &str, mut args: Value) -> anyhow::Result<Value> {
        let roots = self.roots(view).await;
        for root in &roots {
            let v = match self.call(view, root, cmd, &args).await {
                Ok(v) => v,
                Err(e) if matches!(root, Root::Page) => return Err(e),
                Err(_) => continue,
            };
            if v["skip"].as_bool() == Some(true) || v["missing"].as_bool() == Some(true) {
                continue;
            }
            return Ok(v);
        }
        if args["index"].is_u64() {
            anyhow::bail!(
                "No element {} in the last snapshot: take a new one.",
                args["index"]
            );
        }
        // Nothing has the focus or scrolls on its own: the page itself takes it.
        args["force"] = json!(true);
        self.call(view, &Root::Page, cmd, &args).await
    }

    fn snapshot_text(r: &Reading, from: usize) -> String {
        let (text, next) = slice(&r.text, 0, SNAPSHOT_TEXT);
        let mut out = format!("URL: {}\nTitle: {}\n", r.url, r.title);
        if r.above > 0 || r.below > 0 {
            out.push_str(&format!(
                "Scroll: {} px above, {} px below what is on screen\n",
                r.above, r.below
            ));
        }
        out.push_str(&format!("\nPage text:\n{text}"));
        if let Some(next) = next {
            out.push_str(&format!(
                "\n…[{} characters in total: use browser_read with offset {next}, or with find, for the rest]",
                r.text.chars().count()
            ));
        }
        let list: Vec<&str> = r
            .elements
            .iter()
            .skip(from)
            .take(SNAPSHOT_ELEMENTS)
            .map(String::as_str)
            .collect();
        out.push_str("\n\nElements:\n");
        if list.is_empty() {
            out.push_str("(none)");
        } else {
            out.push_str(&list.join("\n"));
        }
        let shown = from + list.len();
        if shown < r.elements.len() {
            out.push_str(&format!(
                "\n…[{} more: browser_snapshot with elements_from {shown}]",
                r.elements.len() - shown
            ));
        }
        out.push_str(&unread_note(&r.unread));
        out
    }

    async fn wait_for(
        &self,
        view: &Webview,
        agent_id: &str,
        args: &Value,
    ) -> anyhow::Result<String> {
        let text = args["text"].as_str().map(str::trim).unwrap_or_default();
        let gone = args["gone"].as_bool().unwrap_or(false);
        let secs = args["seconds"]
            .as_f64()
            .unwrap_or(if text.is_empty() { 2.0 } else { 20.0 })
            .clamp(0.2, 60.0);
        let started = std::time::Instant::now();
        if text.is_empty() {
            tokio::time::sleep(Duration::from_secs_f64(secs)).await;
            self.settle(agent_id, false).await;
            return Ok(format!("Waited {secs:.0} s."));
        }
        loop {
            let mut has = false;
            if !self.private(agent_id).is_empty() {
                // Searching the page itself would tell whether a guess of what is hidden is right.
                has = self
                    .read(view, agent_id, false)
                    .await
                    .is_ok_and(|r| find_in(&one_line(&r.text), &one_line(text), 0).is_some());
            } else {
                for root in self.roots(view).await {
                    // A page in the middle of loading may not answer: look again.
                    if let Ok(v) = self
                        .call(view, &root, "has", &json!({ "base": 0, "text": text }))
                        .await
                    {
                        has |= v["has"].as_bool().unwrap_or(false);
                    }
                }
            }
            if has != gone {
                return Ok(format!(
                    "“{text}” is {} after {:.0} s.",
                    if gone { "gone" } else { "on the page" },
                    started.elapsed().as_secs_f64()
                ));
            }
            if started.elapsed().as_secs_f64() >= secs {
                return Ok(format!(
                    "Waited {secs:.0} s and “{text}” is {}. Take a snapshot to see what the page shows.",
                    if gone { "still there" } else { "not on the page" }
                ));
            }
            tokio::time::sleep(Duration::from_millis(600)).await;
        }
    }

    async fn tabs_tool(&self, agent_id: &str, args: &Value) -> anyhow::Result<String> {
        let tab = args["tab"].as_u64().map(|t| t as u32);
        let wanted = args["action"].as_str().unwrap_or("list");
        if matches!(wanted, "select" | "close") {
            let tab = tab.ok_or_else(|| anyhow::anyhow!("`tab` is required: see the list"))?;
            let known = self
                .tabs
                .lock()
                .unwrap()
                .get(agent_id)
                .is_some_and(|t| t.ids.contains(&tab));
            anyhow::ensure!(known, "there is no tab {tab}: list them first");
            if wanted == "select" {
                self.select_tab(agent_id, tab);
            } else {
                self.close_tab(agent_id, tab);
            }
        }
        let list = self.tabs(agent_id).await;
        if list.is_empty() {
            return Ok("No tabs are open.".into());
        }
        Ok(list
            .iter()
            .map(|t| {
                format!(
                    "{}{} {} ({})",
                    if t.active { "→ " } else { "  " },
                    t.id,
                    if t.title.is_empty() {
                        "untitled"
                    } else {
                        &t.title
                    },
                    t.url
                )
            })
            .collect::<Vec<_>>()
            .join("\n"))
    }
}

fn unread_note(frames: &[String]) -> String {
    if frames.is_empty() {
        return String::new();
    }
    format!(
        "\n\nFrames of other sites in this page that can't be read from here (to use one, open its address with browser_open):\n{}",
        frames
            .iter()
            .take(8)
            .map(|f| format!("- {f}"))
            .collect::<Vec<_>>()
            .join("\n")
    )
}

/// What a page answered to an action, as the agent reads it.
fn said(v: &Value) -> anyhow::Result<String> {
    if let Some(e) = v["error"].as_str() {
        anyhow::bail!("{e}");
    }
    Ok(v["say"].as_str().unwrap_or("Done.").to_string())
}

#[async_trait]
impl BrowserHost for TauriBrowser {
    async fn run(&self, agent_id: &str, action: &str, args: Value) -> anyhow::Result<BrowserReply> {
        let out = self.act_out(agent_id, action, args).await;
        // Whatever the page answers, titles, addresses and errors included.
        let private = self.private(agent_id);
        if private.is_empty() || matches!(action, "where" | "fields") {
            return out;
        }
        match out {
            Ok(mut r) => {
                r.text = private.hide(&r.text);
                Ok(r)
            }
            Err(e) => Err(anyhow::anyhow!("{}", private.hide(&format!("{e:#}")))),
        }
    }
}

impl TauriBrowser {
    /// The form of a page the user is about to fill in.
    async fn fields(&self, view: &Webview, args: &Value) -> anyhow::Result<String> {
        let v = self
            .act(view, "fields", json!({ "fields": args["fields"] }))
            .await?;
        if let Some(e) = v["error"].as_str() {
            anyhow::bail!("{e}");
        }
        anyhow::ensure!(
            v["fields"].is_array(),
            "Those fields are not in the last snapshot: take a new one."
        );
        Ok(v.to_string())
    }

    /// Write what the user filled in. No error here says any of it.
    async fn fill(&self, agent_id: &str, view: &Webview, args: &Value) -> anyhow::Result<()> {
        let values: Vec<String> = serde_json::from_value(args["values"].clone())
            .map_err(|_| anyhow::anyhow!("nothing to fill in"))?;
        let form: FormFields = serde_json::from_value(args["form"].clone())
            .map_err(|_| anyhow::anyhow!("nothing to fill in"))?;
        anyhow::ensure!(values.len() == form.fields.len(), "nothing to fill in");
        // Before the page has them: from here on nothing it says shows them.
        self.private
            .lock()
            .unwrap()
            .entry(agent_id.to_string())
            .or_default()
            .add(&values);
        let v = self
            .act(view, "fill", json!({ "form": form, "values": values }))
            .await
            .map_err(|_| anyhow::anyhow!("the page did not take it: take a snapshot"))?;
        anyhow::ensure!(
            v["ok"].as_bool() == Some(true),
            "The page changed while the user was filling in the form, so nothing was written. Take a snapshot and ask again."
        );
        Ok(())
    }

    async fn upload(&self, view: &Webview, args: &Value, js: &Value) -> anyhow::Result<String> {
        let files = args["files"].as_array().cloned().unwrap_or_default();
        let mut pick = js.clone();
        pick["files"] = Value::Null;
        let v = self.act(view, "pick", pick).await?;
        said(&v)?;
        anyhow::ensure!(
            v["ok"].as_bool() == Some(true),
            "The page changed: take a new snapshot and try again."
        );
        if v["wait"].as_bool() == Some(true) {
            // Its button may take a moment to ask for the file.
            tokio::time::sleep(Duration::from_millis(900)).await;
        }
        let sent = self.send_files(view, &files).await;
        if sent.is_err() {
            let _ = self.act(view, "attach", json!({ "cancel": true })).await;
        }
        sent
    }

    async fn send_files(&self, view: &Webview, files: &[Value]) -> anyhow::Result<String> {
        let b64 = base64::engine::general_purpose::STANDARD;
        for (i, f) in files.iter().enumerate() {
            let name = f["name"].as_str().unwrap_or("file");
            let bytes = tokio::fs::read(f["path"].as_str().unwrap_or_default())
                .await
                .map_err(|_| anyhow::anyhow!("{name} is no longer on disk"))?;
            for part in bytes.chunks(CHUNK) {
                let v = self
                    .act(
                        view,
                        "chunk",
                        json!({ "file": i, "data": b64.encode(part) }),
                    )
                    .await?;
                anyhow::ensure!(
                    v["ok"].as_bool() == Some(true),
                    "The page changed while the files were going in: take a new snapshot and try again."
                );
            }
        }
        let list: Vec<Value> = files
            .iter()
            .map(|f| json!({ "name": f["name"], "mime": f["mime"] }))
            .collect();
        let v = self.act(view, "attach", json!({ "files": list })).await?;
        anyhow::ensure!(
            v["missing"].as_bool() != Some(true),
            "The page changed while the files were going in: take a new snapshot and try again."
        );
        said(&v)
    }

    /// A picture of the page with what is private painted over. The page says what texts it has and
    /// is told which ones to hide, never why.
    async fn picture(
        &self,
        agent_id: &str,
        view: &Webview,
    ) -> anyhow::Result<crate::native::Picture> {
        let private = self.private(agent_id);
        let roots = self.roots(view).await;
        let ask = json!({ "frames": !private.is_empty() && !cfg!(target_os = "macos") });
        let mut veiled = Ok(());
        for root in &roots {
            let first = matches!(root, Root::Page);
            let hidden = async {
                let v = self.call(view, root, "texts", &ask).await?;
                let hide: Vec<usize> = v["texts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .filter(|(_, t)| t.as_str().is_none_or(|t| private.shows(t)))
                    .map(|(i, _)| i)
                    .collect();
                self.call(view, root, "veil", &json!({ "hide": hide }))
                    .await
            }
            .await;
            if let (Err(e), true) = (hidden, first) {
                veiled = Err(e);
                break;
            }
        }
        let pic = match veiled {
            Ok(()) => {
                // One frame, so the page is drawn that way.
                tokio::time::sleep(Duration::from_millis(80)).await;
                crate::native::picture(view).await
            }
            Err(e) => Err(e),
        };
        for root in &roots {
            let _ = self.call(view, root, "unveil", &json!({})).await;
        }
        pic
    }

    async fn act_out(
        &self,
        agent_id: &str,
        action: &str,
        args: Value,
    ) -> anyhow::Result<BrowserReply> {
        let view = match action {
            "open" => {
                let url = args["url"].as_str().unwrap_or_default().to_string();
                let existing = if args["new_tab"].as_bool().unwrap_or(false) {
                    None
                } else {
                    self.webview(agent_id)
                };
                let v = match existing {
                    Some(v) => {
                        if let Some(tab) = self.active(agent_id) {
                            self.page(agent_id, tab)
                                .loading
                                .store(true, Ordering::SeqCst);
                        }
                        v.navigate(url.parse()?)?;
                        v
                    }
                    None => {
                        let (tab, v) = self.open_tab(agent_id, &url)?;
                        self.page(agent_id, tab)
                            .loading
                            .store(true, Ordering::SeqCst);
                        v
                    }
                };
                self.settle(agent_id, true).await;
                v
            }
            "close" => {
                if let Some(tab) = self.active(agent_id) {
                    self.close_tab(agent_id, tab);
                }
                return Ok("Closed.".into());
            }
            "tabs" => return Ok(self.tabs_tool(agent_id, &args).await?.into()),
            _ => self
                .webview(agent_id)
                .ok_or_else(|| anyhow::anyhow!("no page is open: call browser_open first"))?,
        };
        // What the pages' script needs, whatever the action.
        let mut js = args.clone();
        js["base"] = json!(0);
        js["name"] = args["agent_name"].clone();
        js["color"] = json!(args["agent_color"]
            .as_str()
            .filter(|c| c.starts_with('#') && c[1..].chars().all(|c| c.is_ascii_hexdigit()))
            .unwrap_or("#1f6bff"));
        match action {
            "open" | "snapshot" => {
                let r = self.read(&view, agent_id, true).await?;
                let from = args["elements_from"].as_u64().unwrap_or(0) as usize;
                Ok(Self::snapshot_text(&r, from).into())
            }
            "read" => {
                let r = self.read(&view, agent_id, false).await?;
                let mut offset = args["offset"].as_u64().unwrap_or(0) as usize;
                if let Some(what) = args["find"].as_str().filter(|w| !w.trim().is_empty()) {
                    offset = find_in(&r.text, what, offset).ok_or_else(|| {
                        anyhow::anyhow!("“{what}” is not in the page's text from character {offset} on. Pages that load as you scroll may need browser_scroll first.")
                    })?;
                }
                let limit = (args["limit"].as_u64().unwrap_or(READ_TEXT as u64) as usize)
                    .clamp(500, READ_TEXT);
                let total = r.text.chars().count();
                let (text, next) = slice(&r.text, offset, limit);
                let mut out = format!(
                    "URL: {}\nTitle: {}\nCharacters {offset} to {} of {total}\n\n{text}",
                    r.url,
                    r.title,
                    offset + text.chars().count()
                );
                match next {
                    Some(n) => out.push_str(&format!("\n…[continues: offset {n}]")),
                    None if r.cut => {
                        out.push_str("\n…[the page is longer than what can be read at once: scroll or open a part of it]")
                    }
                    None => {}
                }
                out.push_str(&unread_note(&r.unread));
                Ok(out.into())
            }
            "click" | "type" => {
                // The pointer moves there first, so whoever is watching sees what is coming.
                let p = self.act(&view, "point", js.clone()).await?;
                said(&p)?;
                tokio::time::sleep(Duration::from_millis(380)).await;
                let out = said(&self.act(&view, action, js).await?)?;
                if action == "click" || args["submit"].as_bool().unwrap_or(false) {
                    self.settle(agent_id, true).await;
                }
                Ok(format!("{out} Take a snapshot to see the page now.").into())
            }
            "press" => {
                let out = said(&self.act(&view, "press", js).await?)?;
                self.settle(agent_id, true).await;
                Ok(format!("{out} Take a snapshot to see the page now.").into())
            }
            "scroll" => {
                let out = said(&self.act(&view, "scroll", js).await?)?;
                tokio::time::sleep(Duration::from_millis(400)).await;
                Ok(format!("{out} Take a snapshot to see what is there now.").into())
            }
            "where" => {
                let v = self.act(&view, "where", js).await?;
                said(&v)?;
                Ok(v["origin"].as_str().unwrap_or_default().into())
            }
            "fields" => Ok(self.fields(&view, &args).await?.into()),
            "fill" => {
                self.fill(agent_id, &view, &args).await?;
                Ok("Filled in.".into())
            }
            "upload" => {
                let out = self.upload(&view, &args, &js).await?;
                self.settle(agent_id, true).await;
                Ok(format!("{out} Take a snapshot to check that the page took it.").into())
            }
            "wait" => Ok(self.wait_for(&view, agent_id, &args).await?.into()),
            "screenshot" => {
                let pic = self.picture(agent_id, &view).await?;
                let (url, title) = self.state(agent_id).await;
                Ok(BrowserReply {
                    text: format!("Picture of {title} ({url})."),
                    image: Some((pic.mime.to_string(), pic.bytes)),
                })
            }
            _ => anyhow::bail!("unknown browser action {action}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_pages_come_in_parts() {
        assert_eq!(slice("añb", 0, 2), ("añ".into(), Some(2)));
        assert_eq!(slice("añb", 2, 2), ("b".into(), None));
        assert_eq!(slice("añb", 9, 2), (String::new(), None));
        let text = format!("{}Needle here", "x".repeat(1000));
        assert_eq!(find_in(&text, "needle", 0), Some(800));
        assert_eq!(find_in(&text, "needle", 900), Some(900));
        assert_eq!(find_in(&text, "missing", 0), None);
        assert_eq!(find_in("ab", "abc", 0), None);
    }

    #[test]
    fn snapshots_say_what_was_left_out() {
        let r = Reading {
            url: "https://example.com/".into(),
            text: "y".repeat(SNAPSHOT_TEXT + 10),
            elements: (0..200).map(|i| format!("[{i}] a")).collect(),
            unread: vec!["https://other.example/frame".into()],
            ..Default::default()
        };
        let s = TauriBrowser::snapshot_text(&r, 0);
        assert!(s.contains("browser_read with offset 6000"));
        assert!(s.contains("[50 more: browser_snapshot with elements_from 150]"));
        assert!(s.contains("- https://other.example/frame"));
        let s = TauriBrowser::snapshot_text(&r, 150);
        assert!(s.contains("[199] a") && !s.contains("[149] a") && !s.contains("elements_from"));
    }

    #[test]
    fn arguments_are_data_in_the_script() {
        let js = js_call("type", &json!({ "text": "\");alert(1)//\u{2028}" }));
        assert!(js.ends_with(r#"("type",{"text":"\");alert(1)//\u2028"})"#));
    }
}
