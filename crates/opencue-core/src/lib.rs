//! OpenCue core: everything except the UI. The desktop app and the CLI both drive a [`Core`].

pub mod artifacts;
pub mod automations;
pub mod brain;
pub mod bridge;
pub mod browser;
pub mod catalog;
pub mod cli_skills;
pub mod cli_update;
pub mod coding;
pub mod computer;
pub mod context;
mod conversation;
pub mod council;
pub mod dashboard;
pub mod db;
pub mod email;
pub mod events;
pub mod family;
pub mod files;
pub mod github;
pub mod limits;
pub mod llama_app;
pub mod llamacpp;
pub mod local_models;
pub mod mcp;
pub mod mcp_server;
pub mod memory;
pub mod messenger;
pub mod models;
pub mod office;
pub mod paths;
pub mod personaplex;
pub mod plain;
pub mod providers;
pub mod reader;
pub mod secrets;
pub mod skills;
pub mod space_setup;
pub mod storage;
pub mod store;
pub mod templates;
pub mod terminal;
pub mod tools;
pub mod vmpal;
pub mod voice;
pub mod web;

mod runtime;
mod services;

pub use services::{ComputerSettings, VoiceSettings};

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use tokio::sync::{broadcast, oneshot};
use tokio_util::sync::CancellationToken;

pub use events::CoreEvent;
pub use runtime::{MAX_TOOL_STEPS, PLAN_TOOL_STEPS};

use crate::mcp::McpManager;
use crate::models::*;
use crate::paths::Paths;
use crate::providers::{ProviderConfig, ProviderInfo};
use crate::secrets::{provider_key_name, Secrets};
use crate::store::Store;
use crate::web::{WebConfig, WebService};

pub struct Core {
    pub store: Store,
    secrets: Secrets,
    events: broadcast::Sender<CoreEvent>,
    mcp: McpManager,
    web: WebService,
    /// Active run per thread: (run id, cancellation token).
    runs: Mutex<HashMap<String, (String, CancellationToken)>>,
    approvals: Mutex<HashMap<String, oneshot::Sender<bool>>>,
    /// False in the tool server a CLI agent starts: it can't show cards or run other agents.
    primary: bool,
    /// Chats that are on a voice call right now.
    call_threads: Mutex<std::collections::HashSet<String>>,
    /// Sign-ins to catalog apps waiting for the browser to come back.
    catalog_flows: Mutex<HashMap<String, CancellationToken>>,
    pub(crate) wa: Mutex<messenger::WaRuntime>,
    pub(crate) browser_host: Mutex<Option<Arc<dyn browser::BrowserHost>>>,
    /// Models (by provider) that turned out not to take pictures.
    pub(crate) blind_models: Mutex<std::collections::HashSet<String>>,
    /// What each conversation was last told of the agent's memory and profile, by chat and agent.
    pub(crate) frozen: Mutex<HashMap<String, conversation::Known>>,
    /// What goes on in each conversation once the agent answered (its memory, a summary): how to
    /// interrupt it, and how many answers its memory has yet to go through.
    pub(crate) after_answer: Mutex<HashMap<String, (CancellationToken, usize)>>,
    /// Conversations whose summary failed, and when.
    pub(crate) summary_failed: Mutex<HashMap<String, std::time::Instant>>,
    /// Agents (with their model) already warned about a context size that was assumed.
    pub(crate) assumed_told: Mutex<std::collections::HashSet<String>>,
    pub(crate) browser_allowed: Mutex<std::collections::HashSet<String>>,
    /// What the user wrote in a sign-in card, by question, until the page has it. It only ever
    /// lives here: not in the database, the messages or the logs.
    pub(crate) credentials: Mutex<std::collections::HashMap<String, Vec<String>>>,
    /// Docker computers are shared by every agent (mirrors the setting, for sync callers).
    shared_vm: std::sync::atomic::AtomicBool,
    idle_started: std::sync::atomic::AtomicBool,
    /// When each Docker computer was last used, to stop idle ones.
    computer_used: Mutex<HashMap<String, std::time::Instant>>,
    bridge_started: std::sync::atomic::AtomicBool,
    /// Thread each agent is currently answering in, to place its questions.
    active_threads: Mutex<HashMap<String, String>>,
    /// Where a running group takes the work its members hand to each other (they start at once).
    group_chans: Mutex<HashMap<String, tokio::sync::mpsc::UnboundedSender<runtime::Handoff>>>,
    /// The one agent orchestrating a `/plan` run in a group, by group id.
    plan_leads: Mutex<HashMap<String, String>>,
    /// What an @mention in a 1:1 chat tells the agent for the turn that follows.
    mention_hints: Mutex<HashMap<String, String>>,
    skills: skills::Skills,
    /// Recent terminal output per agent for the Computer view.
    computer_logs: Mutex<HashMap<String, String>>,
    /// Model downloads in progress (Settings → Models → Local).
    pub(crate) downloads: local_models::Downloads,
    /// The PersonaPlex server (real-time voice) this app started, if any.
    pub(crate) persona: personaplex::Runtime,
    /// Terminal sessions (Claude Code, Codex… in a pseudo-terminal) that are running.
    pub(crate) terms: terminal::Terminals,
    /// The SPACE installation OpenCue runs for the user (Settings → Computers → SPACE).
    pub(crate) space: space_setup::Setup,
}

impl Core {
    pub async fn open(paths: Paths) -> anyhow::Result<Arc<Self>> {
        Self::open_with(paths, true).await
    }

    /// Open the data folder while another OpenCue process may own it (e.g. `mcp-serve` started
    /// by a CLI agent): runs nothing in the background and leaves in-flight messages alone.
    pub async fn open_secondary(paths: Paths) -> anyhow::Result<Arc<Self>> {
        Self::open_with(paths, false).await
    }

    async fn open_with(paths: Paths, primary: bool) -> anyhow::Result<Arc<Self>> {
        let db = db::open(&paths.database()).await?;
        if primary {
            // Anything left "streaming" by a crash is finished now.
            sqlx::query("UPDATE messages SET status = 'stopped' WHERE status IN ('streaming', 'running', 'awaiting_approval')")
                .execute(&db)
                .await?;
        }
        let store = Store {
            db: db.clone(),
            paths: paths.clone(),
        };
        store.seed_defaults().await?;
        if primary {
            store.enable_auto_memory_once().await?;
            store.add_llamacpp_once().await?;
            store.add_llama_app_once().await?;
        }
        let (events, _) = broadcast::channel(1024);
        Ok(Arc::new(Self {
            store,
            secrets: Secrets::new(paths.secrets_fallback_file()),
            events,
            mcp: McpManager::new(paths.root().join("oauth")),
            web: WebService::new(db),
            runs: Mutex::new(HashMap::new()),
            approvals: Mutex::new(HashMap::new()),
            primary,
            call_threads: Mutex::new(Default::default()),
            catalog_flows: Mutex::new(HashMap::new()),
            wa: Mutex::new(Default::default()),
            browser_host: Mutex::new(None),
            blind_models: Mutex::new(Default::default()),
            frozen: Default::default(),
            after_answer: Default::default(),
            summary_failed: Default::default(),
            assumed_told: Mutex::new(Default::default()),
            browser_allowed: Mutex::new(Default::default()),
            credentials: Mutex::new(Default::default()),
            shared_vm: std::sync::atomic::AtomicBool::new(false),
            idle_started: std::sync::atomic::AtomicBool::new(false),
            computer_used: Mutex::new(HashMap::new()),
            bridge_started: std::sync::atomic::AtomicBool::new(false),
            active_threads: Mutex::new(HashMap::new()),
            group_chans: Mutex::new(HashMap::new()),
            plan_leads: Mutex::new(HashMap::new()),
            mention_hints: Mutex::new(HashMap::new()),
            skills: skills::Skills::new(paths.skills_dir()),
            computer_logs: Mutex::new(HashMap::new()),
            downloads: Default::default(),
            persona: Default::default(),
            terms: Default::default(),
            space: Default::default(),
        }))
    }

    pub async fn open_default() -> anyhow::Result<Arc<Self>> {
        Self::open(Paths::resolve()?).await
    }

    /// Connect enabled MCP servers and start automations in the background.
    pub fn start_background(self: &Arc<Self>) {
        self.start_bridge();
        self.start_catalog();
        self.wa_autostart();
        self.forget_composio();
        self.start_idle_monitor();
        self.start_automations();
        self.warm_volumes();
        let core = self.clone();
        tokio::spawn(async move {
            if let Ok(servers) = core.store.list_mcp_servers().await {
                // VMPal machines start the first time an agent that picked them talks.
                for s in servers
                    .into_iter()
                    .filter(|s| s.enabled && !vmpal::is_vmpal_id(&s.id))
                {
                    let core = core.clone();
                    tokio::spawn(async move {
                        core.mcp.connect(&s).await;
                        core.emit(CoreEvent::McpChanged);
                    });
                }
            }
        });
    }

    /// Ask for every external drive the agents, coding groups and terminals work on, one at a
    /// time, before anything else reaches for them (see [`paths::volume_access`]).
    fn warm_volumes(self: &Arc<Self>) {
        let core = self.clone();
        tokio::spawn(async move {
            let mut dirs: Vec<String> = Vec::new();
            for a in core.store.list_agents().await.unwrap_or_default() {
                dirs.extend(a.settings.working_dir);
            }
            for g in core.store.list_groups().await.unwrap_or_default() {
                if let Some(d) = g.config.get("repo_dir").and_then(|v| v.as_str()) {
                    dirs.push(d.to_string());
                }
            }
            dirs.extend(core.term_saved().await.into_iter().map(|t| t.cwd));
            for d in dirs.iter().filter(|d| !d.trim().is_empty()) {
                paths::volume_access(std::path::Path::new(d.trim())).await;
            }
        });
    }

    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.events.subscribe()
    }

    pub(crate) fn emit(&self, event: CoreEvent) {
        let _ = self.events.send(event);
    }

    pub fn paths(&self) -> &Paths {
        &self.store.paths
    }

    /// How much room OpenCue's data takes, by kind (Settings → Storage).
    pub async fn storage_report(&self) -> anyhow::Result<storage::StorageReport> {
        let root = self.paths().root().to_path_buf();
        Ok(tokio::task::spawn_blocking(move || storage::report(&root)).await?)
    }

    /// Give the database back the room deleted chats left behind, then measure again.
    pub async fn compact_storage(&self) -> anyhow::Result<storage::StorageReport> {
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&self.store.db)
            .await?;
        sqlx::query("VACUUM").execute(&self.store.db).await?;
        self.storage_report().await
    }

    // ---------- threads / agents ----------

    pub async fn threads(&self) -> anyhow::Result<Vec<ThreadSummary>> {
        let busy: HashSet<String> = self.runs.lock().unwrap().keys().cloned().collect();
        let mut threads = self.store.threads().await?;
        for t in &mut threads {
            t.busy = busy.contains(&t.id);
        }
        Ok(threads)
    }

    pub async fn create_agent(&self, new: NewAgent) -> anyhow::Result<Agent> {
        let agent = self.store.create_agent(new).await?;
        self.emit(CoreEvent::ThreadsChanged);
        Ok(agent)
    }

    pub async fn update_agent(&self, id: &str, patch: AgentPatch) -> anyhow::Result<Agent> {
        let mut patch = patch;
        // A working folder must be a real folder; make it if it does not exist yet.
        if let Some(settings) = patch.settings.as_mut() {
            let dir = settings
                .working_dir
                .take()
                .map(|d| d.trim().to_string())
                .filter(|d| !d.is_empty());
            if let Some(dir) = dir {
                let path = std::path::Path::new(&dir);
                anyhow::ensure!(path.is_absolute(), "the working folder must be a full path");
                std::fs::create_dir_all(path)
                    .map_err(|e| anyhow::anyhow!("can't use {dir} as a working folder: {e}"))?;
                anyhow::ensure!(path.is_dir(), "{dir} is not a folder");
                settings.working_dir = Some(dir);
            }
        }
        let agent = self.store.update_agent(id, patch).await?;
        self.emit(CoreEvent::ThreadsChanged);
        Ok(agent)
    }

    pub async fn delete_agent(&self, id: &str) -> anyhow::Result<()> {
        self.stop(id);
        let _ = self.delete_email_account(id).await;
        self.store.delete_agent(id).await?;
        self.emit(CoreEvent::ThreadsChanged);
        Ok(())
    }

    pub async fn create_group(&self, name: &str, agent_ids: &[String]) -> anyhow::Result<Group> {
        let g = self.store.create_group(name, agent_ids).await?;
        self.emit(CoreEvent::ThreadsChanged);
        Ok(g)
    }

    pub async fn create_group_kind(
        &self,
        name: &str,
        agent_ids: &[String],
        kind: &str,
        config: serde_json::Value,
    ) -> anyhow::Result<Group> {
        let g = self
            .store
            .create_group_kind(name, agent_ids, kind, config)
            .await?;
        self.emit(CoreEvent::ThreadsChanged);
        Ok(g)
    }

    pub async fn set_group_kind(&self, id: &str, kind: &str) -> anyhow::Result<()> {
        self.store.set_group_kind(id, kind).await?;
        self.emit(CoreEvent::ThreadsChanged);
        Ok(())
    }

    pub async fn set_group_config(
        &self,
        id: &str,
        config: serde_json::Value,
    ) -> anyhow::Result<()> {
        self.store.set_group_config(id, &config).await?;
        self.emit(CoreEvent::ThreadsChanged);
        Ok(())
    }

    pub async fn delete_group(&self, id: &str) -> anyhow::Result<()> {
        self.stop(id);
        self.store.delete_group(id).await?;
        self.emit(CoreEvent::ThreadsChanged);
        Ok(())
    }

    pub async fn clear_thread(&self, thread_id: &str) -> anyhow::Result<()> {
        self.stop(thread_id);
        self.store.clear_messages(thread_id).await?;
        // The summary covered messages that are now gone.
        self.forget_conversation(thread_id).await;
        self.emit(CoreEvent::ThreadsChanged);
        Ok(())
    }

    /// A fresh start: the messages, the summary of them, the plan and the conversations the agent
    /// had with other agents are all gone (memory, instructions and files stay).
    pub async fn reset_thread(&self, thread_id: &str) -> anyhow::Result<()> {
        self.clear_thread(thread_id).await?;
        let mut agents = vec![];
        if let Some(g) = self.store.get_group(thread_id).await? {
            agents.extend(g.members.iter().map(|m| m.agent_id.clone()));
        } else {
            agents.push(thread_id.to_string());
        }
        for id in agents {
            let _ = self.store.set_plan(&id, "");
            for like in [format!("dm_%{id}%"), format!("wa_{id}_%")] {
                let _ = sqlx::query("DELETE FROM messages WHERE thread_id LIKE ?")
                    .bind(&like)
                    .execute(&self.store.db)
                    .await;
                let _ = sqlx::query("DELETE FROM settings WHERE key LIKE ?")
                    .bind(format!("summary:{like}"))
                    .execute(&self.store.db)
                    .await;
            }
        }
        self.emit(CoreEvent::ThreadsChanged);
        Ok(())
    }

    /// Mark a chat as a voice call (or end it): while it lasts the agent answers like speech.
    pub fn set_call_mode(&self, thread_id: &str, on: bool) {
        let mut calls = self.call_threads.lock().unwrap();
        if on {
            calls.insert(thread_id.to_string());
        } else {
            calls.remove(thread_id);
        }
    }

    // ---------- providers ----------

    pub fn provider_catalog(&self) -> &'static [ProviderInfo] {
        providers::CATALOG
    }

    pub async fn providers(&self) -> anyhow::Result<Vec<ProviderConfig>> {
        let mut list = self.store.list_providers().await?;
        for p in &mut list {
            p.has_key = self
                .secrets
                .get(&provider_key_name(&p.id))
                .is_some_and(|k| !k.is_empty());
        }
        Ok(list)
    }

    pub async fn save_provider(
        &self,
        config: ProviderConfig,
        api_key: Option<String>,
    ) -> anyhow::Result<ProviderConfig> {
        let mut saved = self.store.upsert_provider(&config).await?;
        if let Some(key) = api_key {
            self.secrets
                .set(&provider_key_name(&saved.id), key.trim())?;
        }
        saved.has_key = self.secrets.get(&provider_key_name(&saved.id)).is_some();
        Ok(saved)
    }

    pub async fn delete_provider(&self, id: &str) -> anyhow::Result<()> {
        self.secrets.delete(&provider_key_name(id))?;
        self.store.delete_provider(id).await
    }

    pub(crate) async fn provider_for(
        &self,
        provider_id: &str,
    ) -> anyhow::Result<(ProviderConfig, Arc<dyn providers::LlmProvider>)> {
        let mut cfg = self.store.get_provider(provider_id).await?;
        let mut key = self.secrets.get(&provider_key_name(&cfg.id));
        let auto = cfg.base_url.as_deref().is_none_or(|u| u.trim().is_empty());
        if cfg.kind == providers::ProviderKind::LlamaApp && auto {
            cfg.base_url = Some(format!("{}/v1", llama_app::address().await));
        }
        if cfg.kind == providers::ProviderKind::Llamacpp {
            // No address of its own: the one WorkStudio uses, or whichever default port answers.
            // The Llama app's server comes last (agents set up before it was a provider use it).
            if auto {
                let base = match llama_app::find().await {
                    Some(app) => match llamacpp::find_apart(&app).await {
                        Some(b) => Some(b),
                        None => llamacpp::find().await,
                    },
                    None => llamacpp::find().await,
                };
                if let Some(base) = base {
                    cfg.base_url = Some(format!("{base}/v1"));
                }
            }
            if key.as_deref().is_none_or(str::is_empty) {
                key = llamacpp::workstudio_key();
            }
        }
        let p = providers::build(&cfg, key)?;
        Ok((cfg, p))
    }

    pub async fn list_models(&self, provider_id: &str) -> anyhow::Result<Vec<String>> {
        let (cfg, p) = self.provider_for(provider_id).await?;
        // The Llama app's models are listed once, under its own provider.
        if cfg.kind == providers::ProviderKind::Llamacpp {
            if let (Some(app), Some(base)) = (llama_app::find().await, cfg.effective_base_url()) {
                let listed = self
                    .store
                    .list_providers()
                    .await?
                    .iter()
                    .any(|p| p.enabled && p.kind == providers::ProviderKind::LlamaApp);
                if listed && llamacpp::same_server(&app, &base) {
                    return Ok(vec![]);
                }
            }
        }
        p.list_models().await
    }

    /// How much a model can read at once: `manual` when the user set it, what its server says for a
    /// local one, or a prudent size when it doesn't say.
    pub async fn context_window(
        &self,
        provider_id: &str,
        model: &str,
        manual: Option<usize>,
    ) -> anyhow::Result<context::Window> {
        let (cfg, _) = self.provider_for(provider_id).await?;
        Ok(context::window(&cfg, self.provider_key(&cfg), model, manual, false).await)
    }

    pub(crate) fn provider_key(&self, cfg: &ProviderConfig) -> Option<String> {
        self.secrets
            .get(&provider_key_name(&cfg.id))
            .filter(|k| !k.is_empty())
            .or_else(|| {
                (cfg.kind == providers::ProviderKind::Llamacpp)
                    .then(llamacpp::workstudio_key)
                    .flatten()
            })
    }

    // ---------- MCP ----------

    pub async fn mcp_status(&self) -> anyhow::Result<Vec<McpServerStatus>> {
        let servers = self.store.list_mcp_servers().await?;
        Ok(self.mcp.status(&servers).await)
    }

    pub async fn save_mcp_server(
        self: &Arc<Self>,
        server: McpServerConfig,
    ) -> anyhow::Result<McpServerConfig> {
        let saved = self.store.upsert_mcp_server(&server).await?;
        self.restart_mcp(&saved).await;
        Ok(saved)
    }

    pub async fn import_mcp_json(
        self: &Arc<Self>,
        json: &str,
    ) -> anyhow::Result<Vec<McpServerConfig>> {
        let existing = self.store.list_mcp_servers().await?;
        let mut saved = Vec::new();
        for mut s in mcp::parse_config_json(json)? {
            if let Some(old) = existing.iter().find(|e| e.name == s.name) {
                s.id = old.id.clone(); // re-import updates in place
            }
            let s = self.store.upsert_mcp_server(&s).await?;
            self.restart_mcp(&s).await;
            saved.push(s);
        }
        Ok(saved)
    }

    pub async fn delete_mcp_server(&self, id: &str) -> anyhow::Result<()> {
        self.mcp.disconnect(id).await;
        self.store.delete_mcp_server(id).await?;
        self.emit(CoreEvent::McpChanged);
        Ok(())
    }

    async fn restart_mcp(self: &Arc<Self>, s: &McpServerConfig) {
        self.mcp.disconnect(&s.id).await;
        self.emit(CoreEvent::McpChanged);
        if s.enabled {
            let core = self.clone();
            let s = s.clone();
            tokio::spawn(async move {
                core.mcp.connect(&s).await;
                core.emit(CoreEvent::McpChanged);
            });
        }
    }

    // ---------- web ----------

    pub async fn web_config(&self) -> WebConfig {
        WebConfig {
            searxng_url: self
                .store
                .setting("searxng_url")
                .await
                .ok()
                .flatten()
                .filter(|s| !s.trim().is_empty()),
        }
    }

    pub async fn web_search(
        &self,
        query: &str,
        max: usize,
    ) -> anyhow::Result<Vec<web::SearchResult>> {
        self.web.search(query, max, &self.web_config().await).await
    }

    pub async fn web_fetch(
        &self,
        url: &str,
        offset: usize,
        max_chars: usize,
    ) -> anyhow::Result<String> {
        self.web.fetch(url, offset, max_chars).await
    }

    pub async fn global_memory_enabled(&self) -> bool {
        self.store
            .setting("global_memory_enabled")
            .await
            .ok()
            .flatten()
            .map(|v| v != "false")
            .unwrap_or(true)
    }

    // ---------- approvals / control ----------

    pub fn resolve_approval(&self, approval_id: &str, approved: bool) -> bool {
        let tx = self.approvals.lock().unwrap().remove(approval_id);
        match tx {
            Some(tx) => {
                let _ = tx.send(approved);
                self.emit(CoreEvent::ApprovalResolved {
                    approval_id: approval_id.to_string(),
                    approved,
                });
                true
            }
            None => false,
        }
    }

    /// Stop whatever is running in a thread.
    pub fn stop(&self, thread_id: &str) {
        if let Some((_, token)) = self.runs.lock().unwrap().remove(thread_id) {
            token.cancel();
        }
    }

    pub fn is_busy(&self, thread_id: &str) -> bool {
        self.runs.lock().unwrap().contains_key(thread_id)
    }
}
