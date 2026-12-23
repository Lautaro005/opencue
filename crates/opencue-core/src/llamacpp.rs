//! llama.cpp: `llama-server` speaks the OpenAI API (`/v1/chat/completions`, `/v1/models`) and, in
//! router mode (started without `-m`), loads the model a request names on its own. AI WorkStudio
//! installs it, starts it on port 9931 and keeps its address and optional API key in
//! `~/.workstudio/settings.json` (`llamacpp_url`, `llamacpp_key`). OpenCue uses the same server:
//!
//! * a **llama.cpp** provider is added once (Settings → Models), like Ollama and LM Studio;
//! * when that provider has no base URL of its own, the server is looked for at WorkStudio's
//!   address, then at the default ports of current (9931) and older (8080) builds;
//! * when it has no API key of its own, WorkStudio's key is used.
//!
//! Only `http`/`https` addresses are accepted from WorkStudio's settings, and the key is never
//! logged or shown: it is sent as a Bearer token to that server only.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Where `llama-server` listens by default now (WorkStudio), and by default in older builds.
pub const DEFAULT_PORTS: [u16; 2] = [9931, 8080];
/// How long a found address is trusted before it is looked for again.
const CACHE_FOR: Duration = Duration::from_secs(30);

static FOUND: Mutex<Option<(Instant, Option<String>)>> = Mutex::new(None);

fn workstudio_settings() -> Option<serde_json::Value> {
    let dir = std::env::var_os("WORKSTUDIO_HOME")
        .map(PathBuf::from)
        .or_else(|| directories::UserDirs::new().map(|d| d.home_dir().join(".workstudio")))?;
    let text = std::fs::read_to_string(dir.join("settings.json")).ok()?;
    serde_json::from_str(&text).ok()
}

/// A server address cleaned up: `http(s)://host[:port]`, without a trailing slash or `/v1`.
/// Anything else (another scheme, a path that is not `/v1`, credentials in the URL) is refused.
pub fn clean_base(raw: &str) -> Option<String> {
    let raw = raw.trim().trim_end_matches('/');
    let raw = raw.strip_suffix("/v1").unwrap_or(raw);
    let url = url::Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "" | "/")
    {
        return None;
    }
    Some(url.as_str().trim_end_matches('/').to_string())
}

/// The address WorkStudio was told to use for llama.cpp, if any.
pub fn workstudio_url() -> Option<String> {
    workstudio_settings()?
        .get("llamacpp_url")?
        .as_str()
        .and_then(clean_base)
}

/// The API key WorkStudio sends to llama.cpp, if it has one.
pub fn workstudio_key() -> Option<String> {
    workstudio_settings()?
        .get("llamacpp_key")?
        .as_str()
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(str::to_string)
}

/// The addresses to try, in order.
pub fn candidates() -> Vec<String> {
    let mut out: Vec<String> = workstudio_url().into_iter().collect();
    for p in DEFAULT_PORTS {
        let c = format!("http://127.0.0.1:{p}");
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

async fn answers(client: &reqwest::Client, base: &str, key: Option<&str>) -> bool {
    // `/health` is public on llama-server; `/v1/models` as a fallback (some proxies only route /v1).
    if let Ok(r) = client.get(format!("{base}/health")).send().await {
        if r.status().as_u16() < 500 && r.status().as_u16() != 404 {
            return true;
        }
    }
    let mut req = client.get(format!("{base}/v1/models"));
    if let Some(k) = key {
        req = req.bearer_auth(k);
    }
    matches!(req.send().await, Ok(r) if r.status().is_success())
}

/// The base address (`http://host:port`, without `/v1`) of a running `llama-server`, if one answers.
/// Cached for a short while so building a provider for every message stays cheap.
pub async fn find() -> Option<String> {
    if let Some((at, found)) = FOUND.lock().ok().and_then(|g| g.clone()) {
        if at.elapsed() < CACHE_FOR {
            return found;
        }
    }
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(600))
        .timeout(Duration::from_millis(1200))
        .build()
        .ok()?;
    let key = workstudio_key();
    let mut found = None;
    for base in candidates() {
        if answers(&client, &base, key.as_deref()).await {
            found = Some(base);
            break;
        }
    }
    if let Ok(mut g) = FOUND.lock() {
        *g = Some((Instant::now(), found.clone()));
    }
    found
}

/// Like [`find`], leaving out the Llama app: it is a provider of its own, and its models are listed
/// there. `None` when the app is the only server there is.
pub async fn find_apart(app: &str) -> Option<String> {
    let first = find().await?;
    if !same_server(&first, app) {
        return Some(first);
    }
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(600))
        .timeout(Duration::from_millis(1200))
        .build()
        .ok()?;
    let key = workstudio_key();
    for base in candidates() {
        if !same_server(&base, app) && answers(&client, &base, key.as_deref()).await {
            return Some(base);
        }
    }
    None
}

/// Whether two addresses are the same server, however this computer is written in them.
pub fn same_server(a: &str, b: &str) -> bool {
    let plain = |s: &str| {
        s.trim()
            .trim_end_matches('/')
            .trim_end_matches("/v1")
            .replace("://localhost", "://127.0.0.1")
            .replace("://[::1]", "://127.0.0.1")
            .to_lowercase()
    };
    plain(a) == plain(b)
}

/// Forget the cached address (after the user changes the server, or for tests).
pub fn forget() {
    if let Ok(mut g) = FOUND.lock() {
        *g = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_http_addresses_are_accepted() {
        assert_eq!(
            clean_base("http://127.0.0.1:9931/v1/"),
            Some("http://127.0.0.1:9931".into())
        );
        assert_eq!(
            clean_base(" https://gpu.local:8080 "),
            Some("https://gpu.local:8080".into())
        );
        assert_eq!(clean_base("file:///etc/passwd"), None);
        assert_eq!(clean_base("http://user:pw@127.0.0.1:9931"), None);
        assert_eq!(clean_base("http://127.0.0.1:9931/admin"), None);
        assert_eq!(clean_base("http://127.0.0.1:9931/?x=1"), None);
        assert_eq!(clean_base("not a url"), None);
    }

    #[test]
    fn the_same_server_written_in_other_ways() {
        assert!(same_server(
            "http://localhost:9931/v1",
            "http://127.0.0.1:9931"
        ));
        assert!(!same_server(
            "http://127.0.0.1:8080",
            "http://127.0.0.1:9931"
        ));
    }

    #[test]
    fn default_ports_come_after_workstudio() {
        let c = candidates();
        assert!(c.ends_with(&[
            "http://127.0.0.1:9931".to_string(),
            "http://127.0.0.1:8080".to_string()
        ]));
    }

    #[tokio::test]
    async fn the_provider_is_added_once_and_a_delete_is_respected() {
        use crate::providers::ProviderKind;
        let data = tempfile::tempdir().unwrap();
        let paths = || crate::paths::Paths::at(data.path()).unwrap();
        let core = crate::Core::open(paths()).await.unwrap();
        let mine: Vec<_> = core
            .store
            .list_providers()
            .await
            .unwrap()
            .into_iter()
            .filter(|p| p.kind == ProviderKind::Llamacpp)
            .collect();
        assert_eq!(mine.len(), 1);
        assert!(mine[0].base_url.is_none() && mine[0].enabled);
        core.store.delete_provider(&mine[0].id).await.unwrap();
        core.store.add_llamacpp_once().await.unwrap();
        assert!(!core
            .store
            .list_providers()
            .await
            .unwrap()
            .iter()
            .any(|p| p.kind == ProviderKind::Llamacpp));
    }

    #[tokio::test]
    async fn finds_a_server_that_answers_health() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf).await;
                let _ = s
                    .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 15\r\nconnection: close\r\n\r\n{\"status\":\"ok\"}")
                    .await;
            }
        });
        let client = reqwest::Client::new();
        let base = format!("http://127.0.0.1:{port}");
        assert!(answers(&client, &base, None).await);
        assert!(!answers(&client, "http://127.0.0.1:1", None).await);
    }
}
