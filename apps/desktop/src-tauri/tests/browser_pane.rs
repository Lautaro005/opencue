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

    /// A site to sign in to and hand files in: a file field, a button that opens a hidden one, one
    /// that only makes it when clicked, and an area to drop files on. Once signed in it shows what
    /// it knows of the user everywhere a page can.
    const FORM: &str = "<!doctype html><title>Campus</title>\
        <form id=f><label>Email <input name=email type=email></label>\
        <label>Password <input name=pass type=password></label><button>Sign in</button></form>\
        <p id=hi></p><p id=got>no files</p>\
        <button onclick='hid.click()'>Attach work</button><input id=hid type=file style='display:none' multiple>\
        <button onclick=\"const i=document.createElement('input');i.type='file';i.onchange=()=>show(i.files);setTimeout(()=>i.click(),200)\">Add from device</button>\
        <div id=drop tabindex=0 role=button style='width:200px;height:60px;background:#eee'>Drop here</div>\
        <script>\
        const show=async(l)=>{const t=[];for(const x of l)t.push(x.name+'='+(await x.text()).length+' '+(await x.text()).slice(-4)+' '+x.type);got.textContent='got '+t.join(', ')};\
        hid.onchange=()=>show(hid.files);\
        drop.ondragover=(e)=>e.preventDefault();drop.ondrop=(e)=>{e.preventDefault();show(e.dataTransfer.files)};\
        f.onsubmit=(e)=>{e.preventDefault();const m=f.email.value,p=f.pass.value;hi.textContent='Welcome '+m+', key '+p;\
        document.title='Mail of '+m;history.replaceState(0,'','?u='+encodeURIComponent(m));f.pass.type='text';\
        const i=document.createElement('input');i.setAttribute('aria-label','Echo');i.value=p;document.body.append(i)}\
        </script>";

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
                    let path = req.split_whitespace().nth(1).unwrap_or("/");
                    let body = match path {
                        p if p.starts_with("/form") => FORM.to_string(),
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

    async fn files_and_private_fields(b: &TauriBrowser, port: u16) {
        let shot = tool(
            b,
            "open",
            json!({ "url": format!("http://127.0.0.1:{port}/form") }),
        )
        .await;
        let origin = tool(b, "where", json!({})).await;
        assert_eq!(origin, format!("http://127.0.0.1:{port}"));

        // Files: straight to the hidden field, through the page's buttons, and dropped.
        let dir = tempfile::tempdir().unwrap();
        let big = "x".repeat(2_000_000) + "tail";
        let mut files = vec![];
        for (name, text) in [("one.txt", "hello"), ("two.txt", big.as_str())] {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            files.push(json!({ "name": name, "mime": "text/plain", "path": path }));
        }
        let hidden = number_of(&shot, "(out of sight)");
        for (index, count) in [
            (json!(null), 2),
            (json!(hidden), 1),
            (json!(number_of(&shot, "Attach work")), 2),
            (json!(number_of(&shot, "Add from device")), 1),
            (json!(number_of(&shot, "Drop here")), 2),
        ] {
            let args = json!({ "index": index, "origin": origin, "files": files[..count] });
            tool(b, "upload", args).await;
            pause(300).await;
            let read = tool(b, "read", json!({})).await;
            assert!(read.contains("got one.txt=5 ello text/plain"), "{read}");
            assert_eq!(read.contains("two.txt=2000004 tail"), count == 2, "{read}");
            tool(b, "snapshot", json!({})).await;
        }
        // Not to another site than the one the user agreed to.
        let elsewhere = json!({ "origin": "https://other.example", "files": files });
        assert!(b.run("a1", "upload", elsewhere).await.is_err());

        // Private fields: the page names them; the agent can't write in the password.
        let shot = tool(b, "snapshot", json!({})).await;
        let (mail, pass) = (
            number_of(&shot, "\"Email\""),
            number_of(&shot, "\"Password\""),
        );
        let sneaky = json!({ "index": pass, "text": "guess" });
        assert!(b.run("a1", "type", sneaky).await.is_err());
        let form: Value =
            serde_json::from_str(&tool(b, "fields", json!({ "fields": [mail, pass] })).await)
                .unwrap();
        assert_eq!(form["origin"], origin.as_str());
        assert_eq!(form["fields"][0]["label"], "Email");
        assert_eq!(form["fields"][0]["secret"], false);
        assert_eq!(form["fields"][1]["secret"], true);
        let values = json!(["ada@example.com", "Hunter2 zebra"]);
        let mut wrong = form.clone();
        wrong["origin"] = json!("https://other.example");
        assert!(b
            .run("a1", "fill", json!({ "form": wrong, "values": values }))
            .await
            .is_err());
        tool(b, "fill", json!({ "form": form, "values": values })).await;

        // The page got them and shows them all over; the agent reads none of it.
        let clean = |text: &str| {
            let low = text.to_lowercase();
            for v in ["ada@", "ada%40", "hunter2", "zebra"] {
                assert!(!low.contains(v), "{v} in:\n{text}");
            }
        };
        let shot = tool(b, "snapshot", json!({})).await;
        assert!(shot.contains("private, filled in"), "{shot}");
        clean(&shot);
        clean(&tool(b, "click", json!({ "index": number_of(&shot, "Sign in") })).await);
        pause(500).await;
        for (action, args) in [
            ("snapshot", json!({})),
            ("read", json!({})),
            ("tabs", json!({})),
        ] {
            let text = tool(b, action, args).await;
            clean(&text);
            if action == "read" {
                assert!(text.contains("Welcome •••, key •••"), "{text}");
            }
        }
        // Nor can it find out by guessing.
        for guess in ["ada@example.com", "Hunter2 zebra"] {
            let find = b.run("a1", "read", json!({ "find": guess })).await;
            assert!(find.is_err());
        }
        let pic = b.run("a1", "screenshot", json!({})).await.unwrap();
        clean(&pic.text);
        if let Ok(to) = std::env::var("OPENCUE_SHOT") {
            std::fs::write(format!("{to}.form"), &pic.image.unwrap().1).unwrap();
        }
        // The pane itself stays as it was for the user.
        assert_eq!(b.state("a1").await.1, "Mail of ada@example.com");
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

        files_and_private_fields(&b, port).await;
        b.place("main", "a1", x, y, w, h);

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
