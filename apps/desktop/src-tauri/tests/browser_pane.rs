//! The agent's browser in a real window: the page has to sit exactly in the box the app draws for it
//! (on macOS the app's page starts under the title bar, and the browser once came out one title bar
//! too high), and the agent has to be able to read and use it, frames included.
//!
//! It opens a window, so it has its own `main` (macOS only allows that on the first thread). It runs
//! where there is a screen: macOS, and Linux with a display (`xvfb-run` works).

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn main() {
    println!("browser_pane: skipped (it checks macOS and Linux)");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn main() {
    if cfg!(target_os = "linux")
        && std::env::var_os("DISPLAY").is_none()
        && std::env::var_os("WAYLAND_DISPLAY").is_none()
    {
        println!("browser_pane: skipped (no display)");
        return;
    }
    check::run();
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod check {
    use std::io::{Read, Write};
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use opencue_core::browser::BrowserHost;
    use opencue_desktop_lib::browser::TauriBrowser;
    use serde_json::{json, Value};
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

    /// The box the app draws, in CSS pixels.
    const BOX: (f64, f64, f64, f64) = (300.0, 150.0, 620.0, 400.0);

    const UI: &str = "<!doctype html><title>ui</title><body style='margin:0;background:#fff'>\
        <div style='height:150px;background:#fd0'>address bar</div>";

    fn page(port: u16) -> String {
        format!(
            "<!doctype html><title>Page</title><body style='margin:0'><h1>Hello page</h1>\
             <p id=size></p><button onclick=\"this.textContent='Pressed'\">Press me</button>\
             <input aria-label=Name><a target=_blank href='http://127.0.0.1:{port}/other'>New window</a>\
             <iframe src='http://localhost:{port}/frame' width=400 height=120></iframe>\
             <div style='height:3000px'></div><p>The end</p>\
             <script>const f=()=>size.textContent='size '+innerWidth+'x'+innerHeight;f();addEventListener('resize',f)</script>"
        )
    }

    const FRAME: &str = "<!doctype html><title>Frame</title><p>Cell from another site</p>\
        <button onclick=\"this.textContent='Cell ran'\">Run cell</button>";

    /// A web server with these pages, on any free port.
    fn serve() -> u16 {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                std::thread::spawn(move || {
                    let mut buf = [0u8; 8192];
                    let n = s.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let body = match req.split_whitespace().nth(1).unwrap_or("/") {
                        "/ui" => UI.to_string(),
                        "/frame" => FRAME.to_string(),
                        "/other" => "<title>Other</title><p>Another tab</p>".to_string(),
                        _ => page(port),
                    };
                    let _ = write!(
                        s,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });
        port
    }

    pub fn run() {
        // Never hang the whole suite.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(120));
            eprintln!("browser_pane: took too long");
            std::process::exit(1);
        });
        let port = serve();
        let mut context = opencue_desktop_lib::context();
        let main = context.config().app.windows[0].clone();
        context.config_mut().app.windows.clear();
        context.config_mut().app.security.csp = None;
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().to_path_buf();
        tauri::Builder::default()
            .setup(move |app| {
                let mut main = main.clone();
                main.url = WebviewUrl::External(format!("http://127.0.0.1:{port}/ui").parse()?);
                let ui = WebviewWindowBuilder::from_config(app.handle(), &main)?.build()?;
                let browser = TauriBrowser::new(app.handle().clone(), dir.clone());
                browser.local_frames.store(true, Ordering::SeqCst);
                tauri::async_runtime::spawn(async move {
                    // A failed check is a panic in this task.
                    let done = tauri::async_runtime::spawn(steps(ui, browser, port)).await;
                    match done {
                        Ok(()) => {
                            println!("browser_pane: ok");
                            std::process::exit(0)
                        }
                        Err(e) => {
                            eprintln!("browser_pane: FAILED: {e}");
                            std::process::exit(1)
                        }
                    }
                });
                Ok(())
            })
            .run(context)
            .unwrap();
    }

    async fn pause(ms: u64) {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }

    async fn tool(b: &TauriBrowser, action: &str, args: Value) -> String {
        let mut args = args;
        args["agent_name"] = json!("Ada");
        args["agent_color"] = json!("#1f6bff");
        let out = b.run("a1", action, args).await;
        let out = out.unwrap_or_else(|e| panic!("{action}: {e:#}"));
        println!("--- {action}\n{}", out.text);
        out.text
    }

    /// The number the snapshot gave to the element whose line has this text.
    fn number_of(snapshot: &str, text: &str) -> u64 {
        let line = snapshot
            .lines()
            .find(|l| l.trim_start().starts_with('[') && l.contains(text))
            .unwrap_or_else(|| panic!("no element “{text}” in:\n{snapshot}"));
        line.trim_start()
            .trim_start_matches('[')
            .split(']')
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("no number in {line}"))
    }

    #[cfg(target_os = "macos")]
    async fn in_its_box(ui: &tauri::WebviewWindow, view: &tauri::Webview, when: &str) {
        use opencue_desktop_lib::native::measure;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let tx = std::sync::Mutex::new(Some(tx));
        ui.eval_with_callback("innerHeight", move |v| {
            if let Some(tx) = tx.lock().unwrap().take() {
                let _ = tx.send(v);
            }
        })
        .unwrap();
        let inner: f64 = rx.await.unwrap().parse().unwrap();
        let (left, top, _, free) = measure(view).await.unwrap();
        println!("{when}: left {left}, top {top}, free height {free}, page height {inner}");
        // The app's own page fills what the title bar leaves free: its coordinates start there.
        assert!((inner - free).abs() <= 1.0, "{when}: {inner} != {free}");
        assert!((left - BOX.0).abs() <= 1.0, "{when}: left {left}");
        assert!((top - BOX.1).abs() <= 1.0, "{when}: top {top}");
    }

    #[cfg(not(target_os = "macos"))]
    async fn in_its_box(_: &tauri::WebviewWindow, _: &tauri::Webview, _: &str) {}

    fn view(ui: &tauri::WebviewWindow, tab: u32) -> tauri::Webview {
        ui.app_handle()
            .webviews()
            .into_iter()
            .find(|(l, _)| l.ends_with(&format!("-a1-{tab}")))
            .map(|(_, v)| v)
            .expect("the tab's page")
    }

    async fn steps(ui: tauri::WebviewWindow, b: std::sync::Arc<TauriBrowser>, port: u16) {
        pause(1500).await;
        let (x, y, w, h) = BOX;
        b.place("main", "a1", x, y, w, h);
        let shot = tool(
            &b,
            "open",
            json!({ "url": format!("http://127.0.0.1:{port}/") }),
        )
        .await;
        assert!(shot.contains("Hello page"));
        b.place("main", "a1", x, y, w, h);
        pause(1200).await;
        in_its_box(&ui, &view(&ui, 1), "first tab").await;

        // The whole box shows the page: nothing of it is left for a title bar.
        let read = tool(&b, "read", json!({})).await;
        assert!(read.contains("size "));
        #[cfg(target_os = "macos")]
        assert!(read.contains(&format!("size {w}x{h}")), "{read}");

        // Click, type and scroll.
        tool(
            &b,
            "click",
            json!({ "index": number_of(&shot, "Press me") }),
        )
        .await;
        tool(
            &b,
            "type",
            json!({ "index": number_of(&shot, "Name"), "text": "Grace" }),
        )
        .await;
        let shot = tool(&b, "snapshot", json!({})).await;
        assert!(shot.contains("Pressed") && shot.contains("Grace"));
        tool(&b, "scroll", json!({ "to": "bottom" })).await;
        assert!(tool(&b, "wait", json!({ "text": "The end" }))
            .await
            .contains("on the page"));

        // A frame of another site: only macOS lets the app reach it.
        #[cfg(target_os = "macos")]
        {
            assert!(read.contains("Cell from another site"), "{read}");
            tool(
                &b,
                "click",
                json!({ "index": number_of(&shot, "Run cell") }),
            )
            .await;
            assert!(tool(&b, "read", json!({})).await.contains("Cell ran"));
        }

        let pic = b.run("a1", "screenshot", json!({})).await.unwrap();
        let (mime, bytes) = pic.image.expect("a picture");
        println!("screenshot: {mime}, {} bytes", bytes.len());
        assert!(bytes.len() > 1000);
        if let Ok(to) = std::env::var("OPENCUE_SHOT") {
            std::fs::write(to, &bytes).unwrap();
        }

        // A link for a new window opens a tab, in the same place.
        tool(
            &b,
            "click",
            json!({ "index": number_of(&shot, "New window") }),
        )
        .await;
        pause(1500).await;
        let tabs = tool(&b, "tabs", json!({})).await;
        assert_eq!(tabs.lines().count(), 2, "{tabs}");
        in_its_box(&ui, &view(&ui, 2), "new tab").await;
        assert!(tool(&b, "read", json!({})).await.contains("Another tab"));
        tool(&b, "tabs", json!({ "action": "select", "tab": 1 })).await;
        b.place("main", "a1", x, y, w, h);
        pause(400).await;
        in_its_box(&ui, &view(&ui, 1), "back to the first").await;

        #[cfg(target_os = "macos")]
        {
            // Full screen has no title bar: the UI places the page again, and it still fits.
            ui.set_fullscreen(true).unwrap();
            pause(3500).await;
            b.place("main", "a1", x, y, w, h);
            pause(500).await;
            in_its_box(&ui, &view(&ui, 1), "full screen").await;
            ui.set_fullscreen(false).unwrap();
            pause(3500).await;
            b.place("main", "a1", x, y, w, h);
            pause(500).await;
            in_its_box(&ui, &view(&ui, 1), "out of full screen").await;
        }
    }
}
