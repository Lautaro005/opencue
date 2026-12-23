//! Free, key-less internet access for agents: DuckDuckGo (HTML/lite) + Wikipedia search,
//! optional self-hosted SearXNG, and page fetching converted to Markdown. Results are cached in SQLite.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqlitePool;

const SEARCH_TTL_SECS: i64 = 60 * 60;
/// Results from Wikipedia alone, because the search engine was not answering.
const PARTIAL_TTL_SECS: i64 = 2 * 60;
const FETCH_TTL_SECS: i64 = 6 * 60 * 60;
const BROWSER_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36";

const APP_UA: &str = concat!(
    "OpenCue/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/Lautaro005/opencue)"
);
const MAX_QUERY: usize = 499;
/// How long DuckDuckGo is left alone after "too many requests", when it doesn't say.
const PAUSE: Duration = Duration::from_secs(60);

/// DuckDuckGo answered "too many requests"; how long until it can be asked again.
#[derive(Debug)]
struct Limited(Duration);

impl std::fmt::Display for Limited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "too many searches in a short time; it can be used again in about {} seconds",
            self.0.as_secs().max(1)
        )
    }
}

impl std::error::Error for Limited {}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub source: String,
}

#[derive(Debug, Clone, Default)]
pub struct WebConfig {
    /// When set, SearXNG is queried first.
    pub searxng_url: Option<String>,
}

#[derive(Clone)]
pub struct WebService {
    http: reqwest::Client,
    db: SqlitePool,
    /// DuckDuckGo's two pages without scripts.
    ddg: [String; 2],
    /// Another Wikipedia instead of the one in the query's language (tests).
    wiki: Option<String>,
    /// DuckDuckGo said "too many requests": not asked again until then.
    pause: Arc<Mutex<Option<Instant>>>,
}

impl WebService {
    pub fn new(db: SqlitePool) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(BROWSER_UA)
            .timeout(Duration::from_secs(25))
            .redirect(reqwest::redirect::Policy::limited(8))
            .build()
            .expect("http client");
        Self {
            http,
            db,
            ddg: [
                "https://html.duckduckgo.com/html/".into(),
                "https://lite.duckduckgo.com/lite/".into(),
            ],
            wiki: None,
            pause: Default::default(),
        }
    }

    pub async fn search(
        &self,
        query: &str,
        max: usize,
        cfg: &WebConfig,
    ) -> anyhow::Result<Vec<SearchResult>> {
        let query = query.trim();
        anyhow::ensure!(!query.is_empty(), "empty search query");
        let max = max.clamp(1, 20);
        let key = format!(
            "search:{}:{max}:{query}",
            cfg.searxng_url.as_deref().unwrap_or("ddg")
        );
        let partial = format!("partial:{key}");
        for (key, ttl) in [(&key, SEARCH_TTL_SECS), (&partial, PARTIAL_TTL_SECS)] {
            if let Some(hit) = self.cache_get(key, ttl).await {
                if let Ok(v) = serde_json::from_str(&hit) {
                    return Ok(v);
                }
            }
        }

        let mut results = Vec::new();
        let mut errors = Vec::new();
        let mut limited = false;
        if let Some(url) = cfg.searxng_url.as_deref().filter(|u| !u.trim().is_empty()) {
            match self.searxng(url, query).await {
                Ok(r) => results = r,
                Err(e) => errors.push(format!("searxng: {e}")),
            }
        }
        if results.is_empty() {
            match self.duckduckgo(query).await {
                Ok(r) => results = r,
                Err(e) => {
                    limited = e.is::<Limited>();
                    errors.push(format!("duckduckgo: {e}"));
                }
            }
        }
        let engine_failed = results.is_empty() && !errors.is_empty();
        // Wikipedia fills gaps and is a reliable fallback when DDG rate-limits.
        if results.len() < max {
            match self.wikipedia(query, 3).await {
                Ok(r) => results.extend(
                    r.into_iter()
                        .filter(|w| !results.iter().any(|x| x.url == w.url))
                        .collect::<Vec<_>>(),
                ),
                Err(e) => errors.push(format!("wikipedia: {e}")),
            }
        }
        results.truncate(max);
        if results.is_empty() && !errors.is_empty() {
            let hint = if limited {
                ". Don't repeat the search now: open pages you know with web_fetch, or tell the user \
                 that a SearXNG server set in Settings has no such limit"
            } else {
                ""
            };
            anyhow::bail!("web search failed ({}){hint}", errors.join("; "));
        }
        // What was found without the search engine is not the answer for the next hour.
        let key = if engine_failed { partial } else { key };
        self.cache_put(&key, &serde_json::to_string(&results)?)
            .await;
        Ok(results)
    }

    /// DuckDuckGo's pages without scripts, asked the way their own search form does. It limits how
    /// often a computer can ask; while that lasts it is left alone instead of making it longer.
    async fn duckduckgo(&self, query: &str) -> anyhow::Result<Vec<SearchResult>> {
        if let Some(left) = self.paused() {
            anyhow::bail!(Limited(left));
        }
        // Longer queries are refused.
        let query: String = query.chars().take(MAX_QUERY).collect();
        let mut limited = None;
        for (page, parse) in self.ddg.iter().zip([
            parse_ddg_html as fn(&str) -> Vec<SearchResult>,
            parse_ddg_lite,
        ]) {
            let site = page.trim_end_matches(|c| c != '/').to_string();
            let resp = self
                .http
                .post(page)
                .header("Accept", "text/html,application/xhtml+xml")
                .header("Accept-Language", "en-US,en;q=0.8,es;q=0.6")
                .header("Referer", site)
                .form(&[("q", query.as_str()), ("b", "")])
                .send()
                .await?;
            let status = resp.status().as_u16();
            let wait = retry_after(&resp);
            if status == 429 {
                limited = Some(wait.unwrap_or(PAUSE));
                continue;
            }
            let html = resp.error_for_status()?.text().await?;
            let results = parse(&html);
            if !results.is_empty() {
                return Ok(results);
            }
            // The "are you human" page comes with a 202 or a 200, and no results.
            if status == 202 || is_challenge(&html) {
                limited = Some(wait.unwrap_or(PAUSE));
            }
        }
        match limited {
            Some(wait) => {
                let wait = wait.clamp(Duration::from_secs(5), Duration::from_secs(15 * 60));
                *self.pause.lock().unwrap() = Some(Instant::now() + wait);
                anyhow::bail!(Limited(wait))
            }
            None => Ok(vec![]),
        }
    }

    /// How long until DuckDuckGo can be asked again, if it said "too many requests".
    fn paused(&self) -> Option<Duration> {
        let until = (*self.pause.lock().unwrap())?;
        until.checked_duration_since(Instant::now())
    }

    async fn wikipedia(&self, query: &str, limit: usize) -> anyhow::Result<Vec<SearchResult>> {
        let site = match &self.wiki {
            Some(site) => site.clone(),
            None => format!("https://{}.wikipedia.org", language_of(query)),
        };
        let query: String = query.chars().take(MAX_QUERY / 2).collect();
        let url = url::Url::parse_with_params(
            &format!("{site}/w/api.php"),
            &[
                ("action", "query"),
                ("list", "search"),
                ("format", "json"),
                ("srsearch", query.as_str()),
                ("srlimit", &limit.to_string()),
            ],
        )?;
        let v: Value = self
            .http
            .get(url)
            // Wikipedia asks programs to say what they are, and answers 429 to those that don't.
            .header("User-Agent", APP_UA)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(v.pointer("/query/search")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|r| {
                        let title = r["title"].as_str()?;
                        Some(SearchResult {
                            title: title.to_string(),
                            url: format!("{site}/wiki/{}", title.replace(' ', "_")),
                            snippet: strip_tags(r["snippet"].as_str().unwrap_or_default()),
                            source: "wikipedia".into(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn searxng(&self, base: &str, query: &str) -> anyhow::Result<Vec<SearchResult>> {
        let url = url::Url::parse_with_params(
            &format!("{}/search", base.trim_end_matches('/')),
            &[("q", query), ("format", "json")],
        )?;
        let v: Value = self
            .http
            .get(url)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(v["results"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|r| {
                        Some(SearchResult {
                            title: r["title"].as_str()?.to_string(),
                            url: r["url"].as_str()?.to_string(),
                            snippet: r["content"].as_str().unwrap_or_default().to_string(),
                            source: "searxng".into(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Fetch a page and return Markdown. `offset`/`max_chars` page through long documents.
    pub async fn fetch(
        &self,
        url: &str,
        offset: usize,
        max_chars: usize,
    ) -> anyhow::Result<String> {
        let parsed = url::Url::parse(url)?;
        anyhow::ensure!(
            matches!(parsed.scheme(), "http" | "https"),
            "only http(s) URLs can be fetched"
        );
        let key = format!("fetch:{url}");
        let doc = match self.cache_get(&key, FETCH_TTL_SECS).await {
            Some(hit) => hit,
            None => {
                let mut resp = self.http.get(parsed.clone()).send().await?;
                if resp.status().as_u16() == 429 {
                    // Once more if the site asks for a short wait; otherwise it is said plainly.
                    let wait = retry_after(&resp).unwrap_or(Duration::from_secs(2));
                    if wait <= Duration::from_secs(10) {
                        tokio::time::sleep(wait).await;
                        resp = self.http.get(parsed.clone()).send().await?;
                    }
                    anyhow::ensure!(
                        resp.status().as_u16() != 429,
                        "{} is refusing more requests for now (429 Too Many Requests). Don't retry it: use another page, or the browser if you have it",
                        parsed.host_str().unwrap_or("the site")
                    );
                }
                let resp = resp.error_for_status()?;
                let ctype = resp
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_lowercase();
                let body = resp.text().await?;
                let doc = if ctype.contains("html") || body.trim_start().starts_with('<') {
                    html_to_markdown(&body)
                } else if ctype.starts_with("text/")
                    || ctype.contains("json")
                    || ctype.contains("xml")
                    || ctype.is_empty()
                {
                    body
                } else {
                    anyhow::bail!("unsupported content type: {ctype}");
                };
                self.cache_put(&key, &doc).await;
                doc
            }
        };
        let total = doc.chars().count();
        let max_chars = max_chars.clamp(500, 40_000);
        let chunk: String = doc.chars().skip(offset).take(max_chars).collect();
        let end = offset + chunk.chars().count();
        let mut out = chunk;
        if end < total {
            out.push_str(&format!("\n\n[truncated: showing {offset}-{end} of {total} chars; call web_fetch with offset={end} for more]"));
        }
        Ok(out)
    }

    async fn cache_get(&self, key: &str, ttl_secs: i64) -> Option<String> {
        let row: Option<(String, String)> =
            sqlx::query_as("SELECT body, fetched_at FROM web_cache WHERE key = ?")
                .bind(key)
                .fetch_optional(&self.db)
                .await
                .ok()?;
        let (body, at) = row?;
        let at = chrono::DateTime::parse_from_rfc3339(&at).ok()?;
        (chrono::Utc::now().signed_duration_since(at).num_seconds() < ttl_secs).then_some(body)
    }

    async fn cache_put(&self, key: &str, body: &str) {
        let _ = sqlx::query(
            "INSERT OR REPLACE INTO web_cache (key, body, fetched_at) VALUES (?, ?, ?)",
        )
        .bind(key)
        .bind(body)
        .bind(crate::db::now())
        .execute(&self.db)
        .await;
    }
}

/// The seconds in `Retry-After` (the form with a date is rare and ignored).
fn retry_after(resp: &reqwest::Response) -> Option<Duration> {
    let v = resp.headers().get(reqwest::header::RETRY_AFTER)?;
    v.to_str()
        .ok()?
        .trim()
        .parse()
        .ok()
        .map(Duration::from_secs)
}

fn is_challenge(html: &str) -> bool {
    ["challenge-form", "anomaly-modal", "anomaly.js"]
        .iter()
        .any(|m| html.contains(m))
}

/// The Wikipedia to search: Spanish when the query reads like it, English otherwise.
fn language_of(query: &str) -> &'static str {
    const WORDS: [&str; 24] = [
        "el", "la", "los", "las", "de", "del", "que", "en", "un", "una", "para", "por", "con",
        "como", "cuál", "qué", "cómo", "quién", "es", "al", "sobre", "hoy", "más", "mejor",
    ];
    let q = query.to_lowercase();
    let spanish = q.contains(['ñ', '¿', '¡'])
        || q.split_whitespace().filter(|w| WORDS.contains(w)).count() >= 2;
    if spanish {
        "es"
    } else {
        "en"
    }
}

fn sel(s: &str) -> Selector {
    Selector::parse(s).expect("valid selector")
}

fn text_of(el: scraper::ElementRef) -> String {
    el.text()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// DDG wraps result links in a redirect (`//duckduckgo.com/l/?uddg=<target>`).
fn unwrap_ddg_link(href: &str) -> Option<String> {
    let absolute = if href.starts_with("//") {
        format!("https:{href}")
    } else {
        href.to_string()
    };
    let url = url::Url::parse(&absolute).ok()?;
    if url
        .host_str()
        .is_some_and(|h| h.ends_with("duckduckgo.com"))
    {
        if let Some((_, target)) = url.query_pairs().find(|(k, _)| k == "uddg") {
            return Some(target.into_owned());
        }
        return None; // ads and internal links
    }
    Some(absolute)
}

pub(crate) fn parse_ddg_html(html: &str) -> Vec<SearchResult> {
    let doc = Html::parse_document(html);
    let (result, link, snippet) = (
        sel("div.result"),
        sel("a.result__a"),
        sel(".result__snippet"),
    );
    doc.select(&result)
        .filter(|r| !r.value().classes().any(|c| c == "result--ad"))
        .filter_map(|r| {
            let a = r.select(&link).next()?;
            Some(SearchResult {
                title: text_of(a),
                url: unwrap_ddg_link(a.value().attr("href")?)?,
                snippet: r.select(&snippet).next().map(text_of).unwrap_or_default(),
                source: "duckduckgo".into(),
            })
        })
        .collect()
}

pub(crate) fn parse_ddg_lite(html: &str) -> Vec<SearchResult> {
    let doc = Html::parse_document(html);
    let (link, snippet) = (sel("a.result-link"), sel("td.result-snippet"));
    let snippets: Vec<String> = doc.select(&snippet).map(text_of).collect();
    doc.select(&link)
        .enumerate()
        .filter_map(|(i, a)| {
            Some(SearchResult {
                title: text_of(a),
                url: unwrap_ddg_link(a.value().attr("href")?)?,
                snippet: snippets.get(i).cloned().unwrap_or_default(),
                source: "duckduckgo".into(),
            })
        })
        .collect()
}

pub(crate) fn html_to_markdown(html: &str) -> String {
    let doc = Html::parse_document(html);
    let title = doc
        .select(&sel("title"))
        .next()
        .map(text_of)
        .unwrap_or_default();
    // Prefer the main content region when the page marks one.
    let body_html = ["main", "article", "[role=main]", "body"]
        .iter()
        .find_map(|s| doc.select(&sel(s)).next().map(|e| e.html()))
        .unwrap_or_else(|| html.to_string());
    let converter = htmd::HtmlToMarkdown::builder()
        .skip_tags(vec![
            "script", "style", "noscript", "svg", "nav", "footer", "header", "form", "iframe",
            "button",
        ])
        .build();
    let md = converter.convert(&body_html).unwrap_or_default();
    // Collapse runs of blank lines.
    let re = regex::Regex::new(r"\n{3,}").expect("regex");
    let md = re.replace_all(md.trim(), "\n\n").to_string();
    if title.is_empty() {
        md
    } else {
        format!("# {title}\n\n{md}")
    }
}

fn strip_tags(s: &str) -> String {
    let re = regex::Regex::new(r"<[^>]+>").expect("regex");
    re.replace_all(s, "")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&#039;", "'")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ddg_html_results() {
        let html = r#"<div class="result results_links"><h2><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fwww.rust-lang.org%2F&rut=x">Rust <b>Programming</b> Language</a></h2>
            <a class="result__snippet">A language empowering everyone.</a></div>
            <div class="result result--ad"><a class="result__a" href="//duckduckgo.com/y.js?ad=1">Ad</a></div>"#;
        let r = parse_ddg_html(html);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].url, "https://www.rust-lang.org/");
        assert_eq!(r[0].title, "Rust Programming Language");
        assert_eq!(r[0].snippet, "A language empowering everyone.");
    }

    #[test]
    fn converts_html_to_markdown() {
        let md = html_to_markdown("<html><head><title>T</title><script>x()</script></head><body><nav>menu</nav><main><h1>Hello</h1><p>World <a href='https://a.b'>link</a></p></main></body></html>");
        assert!(md.starts_with("# T"));
        assert!(md.contains("Hello"));
        assert!(md.contains("[link](https://a.b)"));
        assert!(!md.contains("menu"));
        assert!(!md.contains("x()"));
    }

    /// Answers each request with the next response, and keeps the request lines.
    async fn fake(responses: Vec<&'static str>) -> (String, Arc<Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<String>>> = Default::default();
        let log = seen.clone();
        tokio::spawn(async move {
            for r in responses {
                let (mut s, _) = l.accept().await.unwrap();
                let mut buf = vec![0; 16 * 1024];
                let n = s.read(&mut buf).await.unwrap();
                log.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&buf[..n]).to_string());
                let (head, body) = r.split_once('|').unwrap();
                let msg = format!(
                    "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                s.write_all(msg.as_bytes()).await.unwrap();
                s.shutdown().await.ok();
            }
        });
        (base, seen)
    }

    async fn service(ddg: &str, wiki: &str) -> (WebService, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::open(&dir.path().join("t.db")).await.unwrap();
        let mut w = WebService::new(pool);
        w.ddg = [format!("{ddg}/html/"), format!("{ddg}/lite/")];
        w.wiki = Some(wiki.into());
        (w, dir)
    }

    const WIKI: &str =
        r#"200 OK|{"query":{"search":[{"title":"Rust","snippet":"a <b>language</b>"}]}}"#;

    #[tokio::test]
    async fn too_many_requests_pauses_the_engine_and_wikipedia_answers() {
        let (ddg, asked) = fake(vec![
            "429 Too Many Requests\r\nRetry-After: 30|",
            "202 Accepted|<form id=\"challenge-form\"></form>",
        ])
        .await;
        let (wiki, wiki_asked) = fake(vec![WIKI, WIKI, "200 OK|{}"]).await;
        let (w, _dir) = service(&ddg, &wiki).await;
        let cfg = WebConfig::default();
        let r = w.search("rust", 5, &cfg).await.unwrap();
        assert_eq!(r[0].source, "wikipedia");
        assert!(w.paused().is_some());
        // Another search doesn't knock again while it lasts.
        w.search("rust language", 5, &cfg).await.unwrap();
        assert_eq!(asked.lock().unwrap().len(), 2);
        assert!(asked.lock().unwrap()[0].starts_with("POST /html/"));
        assert!(wiki_asked.lock().unwrap()[0].contains("OpenCue/"));
        // With nothing found, the agent is told why and what to do.
        let e = w.search("nothing", 5, &cfg).await.unwrap_err().to_string();
        assert!(
            e.contains("too many searches") && e.contains("web_fetch"),
            "{e}"
        );
    }

    #[tokio::test]
    async fn a_page_that_asks_to_wait_is_tried_once_more() {
        let (site, asked) = fake(vec![
            "429 Too Many Requests\r\nRetry-After: 0|",
            "200 OK\r\nContent-Type: text/plain|hello",
            "429 Too Many Requests\r\nRetry-After: 3600|",
        ])
        .await;
        let (w, _dir) = service(&site, &site).await;
        assert_eq!(
            w.fetch(&format!("{site}/a"), 0, 900).await.unwrap(),
            "hello"
        );
        let e = w.fetch(&format!("{site}/b"), 0, 900).await.unwrap_err();
        assert!(e.to_string().contains("429"), "{e}");
        assert_eq!(asked.lock().unwrap().len(), 3);
    }

    #[test]
    fn wikipedia_in_the_language_of_the_query() {
        assert_eq!(language_of("historia de la república argentina"), "es");
        assert_eq!(language_of("¿quién ganó?"), "es");
        assert_eq!(language_of("rust borrow checker"), "en");
    }
}
