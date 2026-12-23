//! The rest of the family: brain (memory), Lumina (meetings), OpenBlocks (notes), Spaces (mini apps) and
//! AI WorkStudio (the workspace that ties them together). OpenCue does not embed them: it finds them on this computer, starts them,
//! and hands their MCP servers to its agents with one switch, the same way WorkStudio does.
//!
//! * brain: a Python MCP server in `~/.brain`, dashboard on 127.0.0.1:8765.
//! * Lumina: `lumina mcp`, app on 127.0.0.1:47770.
//! * OpenBlocks: `openblocks mcp`, app on 127.0.0.1:47880 (a Markdown vault edited like Notion).
//! * Spaces: `spaces mcp`, app on 127.0.0.1:47990 (or the port it wrote in `~/.spaces/port`).
//! * WorkStudio: `workstudio mcp`, one server with the tools of the others. When it is connected
//!   the direct entries of the other apps are paused so no tool shows up twice.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;

use crate::models::{McpServerConfig, McpTransport};
use crate::Core;

pub const IDS: [&str; 5] = ["brain", "lumina", "openblocks", "spaces", "workstudio"];
/// The apps WorkStudio's hub can serve in one MCP server.
const HUB_APPS: [&str; 4] = ["brain", "lumina", "openblocks", "spaces"];
const PAUSED: &str = "family_paused";

#[derive(Debug, Clone, Serialize, Default)]
pub struct FamilyApp {
    pub id: String,
    pub name: String,
    pub installed: bool,
    /// None when the app has no port to ask (WorkStudio).
    pub running: Option<bool>,
    pub version: Option<String>,
    pub home: Option<String>,
    /// Where its web app answers, if it has one.
    pub url: Option<String>,
    /// `off`, `on` (its own MCP server) or `via_workstudio` (the direct entry is paused).
    pub mcp: String,
    pub install_command: String,
    pub repo_url: String,
    pub can_start: bool,
}

fn home_dir() -> Option<PathBuf> {
    directories::UserDirs::new().map(|d| d.home_dir().to_path_buf())
}

pub(crate) fn app_home(id: &str) -> Option<PathBuf> {
    let (var, folder) = match id {
        "brain" => ("BRAIN_HOME", ".brain"),
        "lumina" => ("LUMINA_HOME", ".lumina"),
        "openblocks" => ("OPENBLOCKS_HOME", ".openblocks"),
        "spaces" => ("SPACES_HOME", ".spaces"),
        _ => return None,
    };
    std::env::var_os(var)
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(folder)))
}

/// A command by name: on the PATH, or where the installers put it.
fn command(name: &str) -> Option<PathBuf> {
    which::which(name).ok().or_else(|| {
        let h = home_dir()?;
        [".local/bin", ".cargo/bin", "bin"]
            .iter()
            .map(|d| h.join(d).join(name))
            .chain(
                (cfg!(windows)).then(|| h.join(".local").join("bin").join(format!("{name}.cmd"))),
            )
            .find(|p| p.is_file())
    })
}

fn workstudio_installed() -> bool {
    if command("workstudio").is_some() {
        return true;
    }
    let mut spots = vec![PathBuf::from("/Applications/AI WorkStudio.app")];
    if let Some(h) = home_dir() {
        spots.push(h.join("Applications").join("AI WorkStudio.app"));
        spots.push(h.join(".local").join("opt").join("workstudio"));
    }
    spots.iter().any(|p| p.exists())
}

fn mac_app(name: &str) -> bool {
    let file = format!("{name}.app");
    PathBuf::from("/Applications").join(&file).exists()
        || home_dir().is_some_and(|h| h.join("Applications").join(&file).exists())
}

/// Spaces' address: its usual port, or the one it wrote down when that one was taken.
fn spaces_url() -> String {
    let port = app_home("spaces")
        .and_then(|h| std::fs::read_to_string(h.join("port")).ok())
        .and_then(|p| p.trim().parse::<u16>().ok())
        .filter(|p| *p >= 1024)
        .unwrap_or(47990);
    format!("http://127.0.0.1:{port}")
}

fn installed(id: &str) -> bool {
    match id {
        "brain" => app_home("brain").is_some_and(|h| h.join("server.py").is_file()),
        "lumina" => {
            command("lumina").is_some()
                || app_home("lumina").is_some_and(|h| h.join("lumina.sh").is_file())
        }
        "openblocks" => command("openblocks").is_some() || mac_app("OpenBlocks"),
        "spaces" => command("spaces").is_some() || mac_app("Spaces"),
        _ => workstudio_installed(),
    }
}

fn version(id: &str) -> Option<String> {
    let home = app_home(id)?;
    let text = std::fs::read_to_string(home.join("VERSION")).ok()?;
    Some(text.trim().trim_start_matches('v').to_string()).filter(|v| !v.is_empty())
}

async fn answers(url: &str, needle: &str) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(900))
        .build()
    else {
        return false;
    };
    match client.get(url).send().await {
        Ok(r) => r.text().await.is_ok_and(|t| t.contains(needle)),
        Err(_) => false,
    }
}

/// The `version` a running app reports on its status endpoint.
async fn reported_version(url: &str) -> Option<String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(900))
        .build()
        .ok()?;
    let v: serde_json::Value = client.get(url).send().await.ok()?.json().await.ok()?;
    v.get("version")
        .and_then(|v| v.as_str())
        .map(|v| v.trim_start_matches('v').to_string())
}

fn url_of(id: &str) -> Option<String> {
    match id {
        "brain" => Some("http://127.0.0.1:8765".into()),
        "lumina" => Some("http://127.0.0.1:47770".into()),
        "openblocks" => Some("http://127.0.0.1:47880".into()),
        "spaces" => Some(spaces_url()),
        _ => None,
    }
}

/// The MCP server OpenCue would start for this app, if it is installed.
pub fn mcp_config(id: &str) -> Option<McpServerConfig> {
    let (name, program, args): (&str, PathBuf, Vec<String>) = match id {
        "brain" => (
            "brain",
            command("uv")?,
            vec![
                "run".into(),
                "--directory".into(),
                app_home("brain")?.display().to_string(),
                "python".into(),
                "server.py".into(),
            ],
        ),
        "lumina" => ("Lumina", command("lumina")?, vec!["mcp".into()]),
        "openblocks" => ("OpenBlocks", command("openblocks")?, vec!["mcp".into()]),
        "spaces" => ("Spaces", command("spaces")?, vec!["mcp".into()]),
        "workstudio" => {
            // Its own tools (the ones for OpenCue) would loop back here, so only the others.
            let only: Vec<&str> = HUB_APPS
                .into_iter()
                .filter(|a| installed(a))
                .chain(["web"])
                .collect();
            (
                "WorkStudio",
                command("workstudio")?,
                vec!["mcp".into(), "--only".into(), only.join(",")],
            )
        }
        _ => return None,
    };
    Some(McpServerConfig {
        id: format!("family-{id}"),
        name: name.into(),
        transport: McpTransport::Stdio,
        command: Some(program.display().to_string()),
        args,
        env: Default::default(),
        url: None,
        headers: Default::default(),
        enabled: true,
    })
}

fn install_command(id: &str) -> &'static str {
    match id {
        "brain" => "curl -fsSL https://raw.githubusercontent.com/Lautaro005/brain/main/install.sh | bash",
        "lumina" => "curl -fsSL https://raw.githubusercontent.com/Lautaro005/lumina/main/install.sh | sh",
        "openblocks" => "curl -fsSL https://raw.githubusercontent.com/Lautaro005/openblocks/main/install.sh | sh",
        "spaces" => "curl -fsSL https://raw.githubusercontent.com/Lautaro005/Spaces/main/install.sh | sh",
        _ => "curl -fsSL https://raw.githubusercontent.com/Lautaro005/workstudio/main/install.sh | sh -s -- --all",
    }
}

fn repo_url(id: &str) -> &'static str {
    match id {
        "brain" => "https://github.com/Lautaro005/brain",
        "lumina" => "https://github.com/Lautaro005/lumina",
        "openblocks" => "https://github.com/Lautaro005/openblocks",
        "spaces" => "https://github.com/Lautaro005/Spaces",
        _ => "https://github.com/Lautaro005/workstudio",
    }
}

fn display_name(id: &str) -> &'static str {
    match id {
        "brain" => "brain",
        "lumina" => "Lumina",
        "openblocks" => "OpenBlocks",
        "spaces" => "Spaces",
        _ => "AI WorkStudio",
    }
}

impl Core {
    /// What is installed, what is running and what is wired to the agents.
    pub async fn family_status(&self) -> Vec<FamilyApp> {
        let servers = self.store.list_mcp_servers().await.unwrap_or_default();
        let on = |id: &str| {
            servers
                .iter()
                .any(|s| s.id == format!("family-{id}") && s.enabled)
        };
        let paused = self
            .store
            .setting(PAUSED)
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
        let spaces_status = format!("{}/api/status", spaces_url());
        let (brain_up, lumina_up, blocks_up, spaces_up) = tokio::join!(
            answers("http://127.0.0.1:8765/api/version", "current"),
            answers("http://127.0.0.1:47770/api/status", "stt_engine"),
            answers("http://127.0.0.1:47880/api/status", "openblocks"),
            answers(&spaces_status, "\"spaces\"")
        );
        let blocks_version = if blocks_up {
            reported_version("http://127.0.0.1:47880/api/status").await
        } else {
            None
        };
        let spaces_version = if spaces_up {
            reported_version(&spaces_status).await
        } else {
            None
        };
        IDS.iter()
            .map(|id| {
                let is_installed = installed(id);
                let mcp = if on(id) {
                    "on"
                } else if paused.split(',').any(|p| p == *id) && on("workstudio") {
                    "via_workstudio"
                } else {
                    "off"
                };
                FamilyApp {
                    id: id.to_string(),
                    name: display_name(id).into(),
                    installed: is_installed,
                    running: match *id {
                        "brain" => Some(brain_up),
                        "lumina" => Some(lumina_up),
                        "openblocks" => Some(blocks_up),
                        "spaces" => Some(spaces_up),
                        _ => None,
                    },
                    version: match *id {
                        "openblocks" => blocks_version.clone(),
                        "spaces" => spaces_version.clone(),
                        _ => version(id),
                    },
                    home: app_home(id).map(|h| h.display().to_string()),
                    url: url_of(id),
                    mcp: mcp.into(),
                    install_command: install_command(id).into(),
                    repo_url: repo_url(id).into(),
                    can_start: is_installed,
                }
            })
            .collect()
    }

    /// Give the agents the app's tools, or take them away.
    pub async fn family_set_mcp(
        self: &Arc<Self>,
        id: &str,
        enabled: bool,
    ) -> anyhow::Result<Vec<FamilyApp>> {
        anyhow::ensure!(IDS.contains(&id), "unknown app");
        let servers = self.store.list_mcp_servers().await?;
        let key = format!("family-{id}");
        if enabled {
            anyhow::ensure!(
                installed(id),
                "{} is not installed on this computer",
                display_name(id)
            );
            let cfg = mcp_config(id).ok_or_else(|| {
                anyhow::anyhow!(
                    "{} is installed, but its command was not found{}",
                    display_name(id),
                    if id == "brain" {
                        " (brain needs `uv`)"
                    } else {
                        ""
                    }
                )
            })?;
            self.save_mcp_server(cfg).await?;
            if id == "workstudio" {
                // One server with everything: pause the direct ones so no tool shows up twice.
                let mut paused = vec![];
                for other in HUB_APPS {
                    if let Some(s) = servers
                        .iter()
                        .find(|s| s.id == format!("family-{other}") && s.enabled)
                    {
                        let mut s = s.clone();
                        s.enabled = false;
                        self.save_mcp_server(s).await?;
                        paused.push(other);
                    }
                }
                self.store.set_setting(PAUSED, &paused.join(",")).await?;
            }
        } else if let Some(s) = servers.iter().find(|s| s.id == key) {
            let mut s = s.clone();
            s.enabled = false;
            self.save_mcp_server(s).await?;
            if id == "workstudio" {
                let paused = self.store.setting(PAUSED).await?.unwrap_or_default();
                for other in paused.split(',').filter(|p| !p.is_empty()) {
                    if let Some(s) = servers.iter().find(|s| s.id == format!("family-{other}")) {
                        let mut s = s.clone();
                        s.enabled = true;
                        self.save_mcp_server(s).await?;
                    }
                }
                self.store.set_setting(PAUSED, "").await?;
            }
        }
        Ok(self.family_status().await)
    }

    /// Whether the agent has an app's tools, from the app itself or through WorkStudio.
    async fn agent_reaches(&self, app: &str, agent: &crate::models::Agent) -> bool {
        let servers = self.store.list_mcp_servers().await.unwrap_or_default();
        servers.iter().any(|s| {
            s.enabled
                && (agent.settings.mcp_all || agent.settings.mcp_servers.contains(&s.id))
                && (s.id == format!("family-{app}")
                    || (s.id == "family-workstudio" && hub_serves(s, app)))
        })
    }

    /// How to use Spaces, for agents that have its tools (directly or through WorkStudio).
    pub(crate) async fn spaces_prompt(&self, agent: &crate::models::Agent) -> String {
        if !self.agent_reaches("spaces", agent).await {
            return String::new();
        }
        "\n\n## Spaces (the user's mini apps)\n\
         Spaces runs small local apps, each isolated in its own folder (tools `list_spaces`, `list_templates`, `create_space`, `read_file`, `write_file`, `edit_file`, `run_space`, `space_logs`, `check_space`, `call_space`, `call_tool`). \
         Use it when the user wants an app, a tool or a demo they can keep and open again; for a one-off page or document use an artifact instead. \
         List the spaces before making one with a similar name, start from a template, and after a change run the space and test it before saying it works: read its logs when something fails. \
         Then give the user its address. A space reaches models only through Spaces, never with keys written in its code. \
         Deleting a space, giving it internet or running a Docker one waits for the user's answer in the Spaces app: say so instead of retrying."
            .into()
    }

    /// How to use OpenBlocks, for agents that have its tools (directly or through WorkStudio).
    pub(crate) async fn openblocks_prompt(&self, agent: &crate::models::Agent) -> String {
        if !self.agent_reaches("openblocks", agent).await {
            return String::new();
        }
        "\n\n## OpenBlocks (the user's notes)\n\
         The user writes their notes in OpenBlocks, a vault of Markdown pages (tools `search_pages`, `read_page`, `list_pages`, `backlinks`, `create_page`, `edit_page`, `set_property`). \
         When they mention their notes, a project, a client or a document, search it first (try two or three wordings) and read the pages that matter before answering; cite them as [[Title]]. \
         When they ask you to write something down, or you produce a document they will keep (a plan, meeting notes, a summary, a checklist), put it in a page instead of pasting it: \
         edit the page that already covers the topic with the smallest change that does the job (append, insert_after, replace_text), or create one in a fitting folder. \
         Keep insights and decisions, not raw data, and keep the folder layout stable. Every change you make shows the user an Undo button in OpenBlocks."
            .into()
    }

    /// Save a text as a new OpenBlocks page (in `OpenCue/<agent>`), through OpenBlocks' own MCP
    /// server, which works whether or not the app is open. Returns the page's path in the vault.
    pub async fn save_to_openblocks(
        &self,
        agent: Option<&str>,
        text: &str,
    ) -> anyhow::Result<String> {
        let text = text.trim();
        anyhow::ensure!(!text.is_empty(), "there is nothing to save");
        let cfg = mcp_config("openblocks").ok_or_else(|| {
            anyhow::anyhow!(
                "OpenBlocks is not installed on this computer (Settings → Apps → WorkStudio)"
            )
        })?;
        let tools = self.mcp.tools(std::slice::from_ref(&cfg)).await;
        if tools.is_empty() {
            self.mcp.connect(&cfg).await;
        }
        let (title, body) = page_from_text(text);
        let who = agent.map(str::trim).filter(|a| !a.is_empty());
        let folder = match who {
            Some(a) => format!("OpenCue/{}", a.replace(['/', '\\'], "-")),
            None => "OpenCue".into(),
        };
        let footer = format!(
            "\n\n---\n*Saved from OpenCue{} · {}*",
            who.map(|a| format!(" · {a}")).unwrap_or_default(),
            chrono::Local::now().format("%Y-%m-%d %H:%M")
        );
        let (out, is_error) = self
            .mcp
            .call(
                &cfg.id,
                "create_page",
                serde_json::json!({ "title": title, "folder": folder, "content": format!("{body}{footer}") }),
            )
            .await?;
        anyhow::ensure!(!is_error, "OpenBlocks could not save it: {out}");
        Ok(out)
    }

    /// Start an app (its server, or the app itself) without waiting for it.
    pub async fn family_start(&self, id: &str) -> anyhow::Result<()> {
        anyhow::ensure!(installed(id), "{} is not installed", display_name(id));
        let (program, args): (PathBuf, Vec<String>) = match id {
            "brain" => (
                command("brain")
                    .unwrap_or_else(|| app_home("brain").unwrap_or_default().join("brain.sh")),
                vec!["--no-browser".into()],
            ),
            "lumina" => (
                command("lumina")
                    .ok_or_else(|| anyhow::anyhow!("the `lumina` command was not found"))?,
                vec!["serve".into(), "--port".into(), "47770".into()],
            ),
            "openblocks" => match command("openblocks") {
                Some(cli) => (cli, vec!["serve".into()]),
                None if cfg!(target_os = "macos") => (
                    PathBuf::from("open"),
                    vec!["-a".into(), "OpenBlocks".into()],
                ),
                None => anyhow::bail!("the `openblocks` command was not found"),
            },
            "spaces" => match command("spaces") {
                Some(cli) => (cli, vec!["serve".into()]),
                None if cfg!(target_os = "macos") => {
                    (PathBuf::from("open"), vec!["-a".into(), "Spaces".into()])
                }
                None => anyhow::bail!("the `spaces` command was not found"),
            },
            _ => {
                if cfg!(target_os = "macos") && command("workstudio").is_none() {
                    (
                        PathBuf::from("open"),
                        vec!["-a".into(), "AI WorkStudio".into()],
                    )
                } else {
                    (
                        command("workstudio").ok_or_else(|| {
                            anyhow::anyhow!("the `workstudio` command was not found")
                        })?,
                        vec![],
                    )
                }
            }
        };
        let mut cmd = std::process::Command::new(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0008);
        }
        cmd.spawn()
            .map_err(|e| anyhow::anyhow!("could not start {}: {e}", display_name(id)))?;
        Ok(())
    }
}

/// Whether a saved WorkStudio entry asks its hub for this app (`--only brain,spaces,web`).
fn hub_serves(ws: &McpServerConfig, app: &str) -> bool {
    match ws.args.iter().position(|a| a == "--only") {
        Some(i) => ws
            .args
            .get(i + 1)
            .is_some_and(|list| list.split(',').any(|a| a == app)),
        None => installed(app),
    }
}

/// A page title (the first heading, or the start of the first line) and the body without it.
fn page_from_text(text: &str) -> (String, String) {
    let first = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let heading = first.starts_with('#');
    let clean: String = first
        .trim_start_matches('#')
        .replace(['*', '_', '`', '[', ']'], "")
        .trim()
        .to_string();
    let mut title: String = clean.chars().take(60).collect();
    if clean.chars().count() > 60 {
        if let Some(cut) = title.rfind(' ') {
            title.truncate(cut);
        }
        title.push('…');
    }
    let title = title.replace(['/', '\\', ':'], "-");
    let title = if title.is_empty() {
        "Note from OpenCue".to_string()
    } else {
        title
    };
    let body = if heading {
        text.trim_start()
            .split_once('\n')
            .map_or("", |x| x.1)
            .trim()
            .to_string()
    } else {
        text.to_string()
    };
    (title, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_take_their_title_from_the_text() {
        assert_eq!(
            page_from_text("# Plan Q3\n\n- one"),
            ("Plan Q3".into(), "- one".into())
        );
        let (t, b) = page_from_text("Short answer: yes.\nMore");
        assert_eq!(t, "Short answer- yes.");
        assert!(b.starts_with("Short answer"));
        let long = "word ".repeat(30);
        assert!(page_from_text(&long).0.ends_with('…'));
    }

    #[test]
    fn every_app_has_names_and_install_commands() {
        for id in IDS {
            assert!(!display_name(id).is_empty());
            assert!(install_command(id).starts_with("curl"));
            assert!(repo_url(id).contains("Lautaro005"));
        }
        assert!(mcp_config("nope").is_none());
    }

    #[test]
    fn workstudio_serves_only_the_apps_it_was_asked_for() {
        let mut ws = McpServerConfig {
            id: "family-workstudio".into(),
            name: "WorkStudio".into(),
            transport: McpTransport::Stdio,
            command: Some("workstudio".into()),
            args: ["mcp", "--only", "brain,openblocks,web"]
                .map(String::from)
                .to_vec(),
            env: Default::default(),
            url: None,
            headers: Default::default(),
            enabled: true,
        };
        assert!(hub_serves(&ws, "openblocks"));
        assert!(!hub_serves(&ws, "spaces"));
        ws.args[2] = "brain,spaces,web".into();
        assert!(hub_serves(&ws, "spaces"));
    }
}
