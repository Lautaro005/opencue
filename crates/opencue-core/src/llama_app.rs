//! The Llama app for Mac (<https://github.com/ggml-org/Llama-macOS>): a menu bar app that downloads
//! models and serves them with llama.cpp at `http://localhost:9931/v1`. It is a provider of its own,
//! apart from **llama.cpp**, which stands for a server the user (or AI WorkStudio) started.
//!
//! Both can answer on the same port, so the app is recognised by its models: it writes the ones it
//! serves in `~/Library/Application Support/Llama/models.ini`, one section each. When the server on
//! the port has those, it is the app, and its models are listed here only (see
//! [`crate::llamacpp::find_apart`]). Nothing of the app's is changed; that file is only read.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Where the app serves unless the user changed it in its settings.
pub const DEFAULT_PORT: u16 = 9931;
const CACHE_FOR: Duration = Duration::from_secs(30);

type Found = Option<(Instant, Option<String>)>;
static FOUND: Mutex<Found> = Mutex::new(None);

fn folder() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("OPENCUE_LLAMA_APP_DIR") {
        return Some(dir.into());
    }
    if !cfg!(target_os = "macos") {
        return None;
    }
    Some(
        directories::UserDirs::new()?
            .home_dir()
            .join("Library/Application Support/Llama"),
    )
}

/// The names in square brackets of the app's model list.
fn sections(ini: &str) -> Vec<String> {
    ini.lines()
        .filter_map(|l| l.trim().strip_prefix('[')?.strip_suffix(']'))
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "*")
        .map(str::to_string)
        .collect()
}

fn own_models() -> Option<Vec<String>> {
    let text = std::fs::read_to_string(folder()?.join("models.ini")).ok()?;
    Some(sections(&text))
}

/// Whether the app has been used on this computer.
pub fn installed() -> bool {
    folder().is_some_and(|d| d.join("models.ini").exists())
}

/// The port in the app's settings, if the user changed it.
async fn port() -> u16 {
    if !cfg!(target_os = "macos") {
        return DEFAULT_PORT;
    }
    let read = tokio::process::Command::new("/usr/bin/defaults")
        .args(["read", "app.llama.Llama", "serverPort"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    tokio::time::timeout(Duration::from_secs(2), read)
        .await
        .ok()
        .and_then(Result::ok)
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
        .filter(|p| *p >= 1024)
        .unwrap_or(DEFAULT_PORT)
}

/// Whether a server's model list is the app's.
fn is_app(list: &Value, own: &[String]) -> bool {
    list["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str())
        .any(|id| own.iter().any(|o| o == id))
}

/// Whether the server at `base` (without `/v1`) is the app.
pub async fn serves(base: &str) -> bool {
    let Some(own) = own_models().filter(|m| !m.is_empty()) else {
        return false;
    };
    let Ok(client) = reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(600))
        .timeout(Duration::from_millis(1500))
        .build()
    else {
        return false;
    };
    let Ok(r) = client.get(format!("{base}/v1/models")).send().await else {
        return false;
    };
    r.json::<Value>().await.is_ok_and(|v| is_app(&v, &own))
}

/// The app's address (without `/v1`) while it is running. Cached for a short while.
pub async fn find() -> Option<String> {
    if let Some((at, found)) = FOUND.lock().unwrap().clone() {
        if at.elapsed() < CACHE_FOR {
            return found;
        }
    }
    let found = if installed() {
        let base = format!("http://127.0.0.1:{}", port().await);
        serves(&base).await.then_some(base)
    } else {
        None
    };
    *FOUND.lock().unwrap() = Some((Instant::now(), found.clone()));
    found
}

/// The address to talk to: the running app's, or where it would be.
pub async fn address() -> String {
    match find().await {
        Some(a) => a,
        None => format!("http://127.0.0.1:{}", port().await),
    }
}

/// Forget the cached address (for tests).
pub fn forget() {
    *FOUND.lock().unwrap() = None;
}

/// The models that can chat: the app also serves ones for embeddings, which it tags.
pub fn chat_models(list: &Value) -> Vec<String> {
    let mut out: Vec<String> = list["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| {
            let tags: Vec<&str> = m["tags"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            tags.contains(&"chat")
                || !tags
                    .iter()
                    .any(|t| t.starts_with("embed") || *t == "rerank")
        })
        .filter_map(|m| m["id"].as_str().map(str::to_string))
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_app_is_recognised_by_its_models() {
        let own = sections("; made by Llama\nversion = 1\n[*]\nx = 1\n\n[ggml-org/gemma:Q4_K_M]\nctx-size = 32768\n");
        assert_eq!(own, ["ggml-org/gemma:Q4_K_M"]);
        assert!(is_app(
            &json!({"data":[{"id":"ggml-org/gemma:Q4_K_M"}]}),
            &own
        ));
        assert!(!is_app(&json!({"data":[{"id":"other"}]}), &own));
        assert!(!is_app(&json!({"data":[]}), &own));
    }

    #[test]
    fn embedding_models_are_not_offered() {
        let v =
            json!({"data":[{"id":"b"},{"id":"a","tags":["chat"]},{"id":"e","tags":["embedding"]}]});
        assert_eq!(chat_models(&v), ["a", "b"]);
    }
}
