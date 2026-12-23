//! What the browser pane needs from each system's web view beyond what Tauri offers: placing a page
//! exactly over a box of the app's own page (macOS), running scripts in frames of other sites
//! (macOS) and taking a picture of the page (all of them).

use std::time::Duration;

use tauri::Webview;
use tokio::sync::oneshot;

/// A picture of the page and its type.
pub struct Picture {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

/// Where a page goes inside the view of the app's own page, as `(x, y)` of that view.
///
/// The box comes in CSS pixels from the top left of the app's page. That page does not always start
/// where its view starts: on macOS the view reaches the top of the window, under the title bar, and
/// WebKit moves the page down by `inset` so the bar doesn't cover it. A page placed without counting
/// the inset lands one title bar too high: over the toolbar, with a gap below.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn origin_in_view(
    x: f64,
    y: f64,
    height: f64,
    inset: f64,
    view_height: f64,
    flipped: bool,
) -> (f64, f64) {
    let top = y + inset.max(0.0);
    if flipped {
        (x, top)
    } else {
        (x, view_height - top - height)
    }
}

/// Take a picture of what the page shows.
pub async fn picture(view: &Webview) -> anyhow::Result<Picture> {
    let (tx, rx) = oneshot::channel();
    view.with_webview(move |w| sys::picture(w, tx))?;
    let pic = tokio::time::timeout(Duration::from_secs(20), rx)
        .await
        .map_err(|_| anyhow::anyhow!("the page could not be captured in time"))???;
    anyhow::ensure!(!pic.bytes.is_empty(), "the page could not be captured");
    Ok(pic)
}

#[cfg(target_os = "macos")]
pub use sys::{attach, eval_in_frame, frames, measure, Frame};

type Send1<T> = oneshot::Sender<anyhow::Result<T>>;

#[cfg(target_os = "macos")]
mod sys {
    use std::ptr::NonNull;
    use std::sync::Mutex;
    use std::time::Duration;

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::{msg_send, sel};
    use objc2_foundation::{NSArray, NSData, NSDictionary, NSPoint, NSRect, NSSize, NSString};
    use tauri::webview::PlatformWebview;
    use tauri::Webview;
    use tokio::sync::oneshot;

    use super::{Picture, Send1};

    /// A native object that may cross threads: it is only touched on the main one.
    struct Held(Retained<AnyObject>);
    // SAFETY: the object is retained here and only used inside main-thread callbacks.
    unsafe impl Send for Held {}
    // SAFETY: see above.
    unsafe impl Sync for Held {}

    fn held(ptr: *mut AnyObject) -> Option<Held> {
        // SAFETY: the pointer is null or a live object the system handed us on the main thread.
        unsafe { Retained::retain(ptr) }.map(Held)
    }

    /// How far down the page starts inside its own view: the height of the title bar while the view
    /// reaches under it, zero in full screen.
    unsafe fn top_inset(view: &AnyObject) -> f64 {
        // What WebKit is using right now, when it says so.
        let says: bool = msg_send![view, respondsToSelector: sel!(_topContentInset)];
        if says {
            let inset: f64 = msg_send![view, _topContentInset];
            return inset.max(0.0);
        }
        // Otherwise the way WebKit works it out: where the part of the window that nothing covers
        // starts, seen from the view.
        let window: *mut AnyObject = msg_send![view, window];
        if window.is_null() {
            return 0.0;
        }
        let free: NSRect = msg_send![window, contentLayoutRect];
        let nowhere: *mut AnyObject = std::ptr::null_mut();
        let free: NSRect = msg_send![view, convertRect: free, fromView: nowhere];
        let flipped: bool = msg_send![view, isFlipped];
        if flipped {
            free.origin.y.max(0.0)
        } else {
            let b: NSRect = msg_send![view, bounds];
            (b.size.height - free.origin.y - free.size.height).max(0.0)
        }
    }

    /// Make `child` a view inside `ui` (the app's own page) at these coordinates, in CSS pixels from
    /// the top left of that page. Safe to call again and again as the box moves.
    pub fn attach(child: &Webview, ui: &Webview, x: f64, y: f64, w: f64, h: f64) {
        let ui = ui.clone();
        let _ = child.with_webview(move |cw| {
            let Some(child) = held(cw.inner() as *mut AnyObject) else {
                return;
            };
            let _ = ui.with_webview(move |uw| {
                let child = child;
                let Some(parent) = held(uw.inner() as *mut AnyObject) else {
                    return;
                };
                // SAFETY: both views are live WKWebViews and this runs on the main thread.
                unsafe {
                    let (parent, child): (&AnyObject, &AnyObject) = (&parent.0, &child.0);
                    let current: *mut AnyObject = msg_send![child, superview];
                    if !std::ptr::eq(current, parent as *const AnyObject as *mut AnyObject) {
                        let _: () = msg_send![parent, addSubview: child];
                    }
                    // Fixed: a resizing parent must not stretch it; the UI places it again itself.
                    let _: () = msg_send![child, setAutoresizingMask: 0usize];
                    // The page inside never sits under the title bar, so it needs no room for one.
                    // (It is born far off screen, where WebKit could think that it does.)
                    let can: bool = msg_send![child, respondsToSelector: sel!(_setAutomaticallyAdjustsContentInsets:)];
                    if can {
                        let _: () = msg_send![child, _setAutomaticallyAdjustsContentInsets: false];
                    }
                    let can: bool =
                        msg_send![child, respondsToSelector: sel!(_setTopContentInset:)];
                    if can {
                        let _: () = msg_send![child, _setTopContentInset: 0.0f64];
                    }
                    let flipped: bool = msg_send![parent, isFlipped];
                    let bounds: NSRect = msg_send![parent, bounds];
                    let (left, top) = super::origin_in_view(
                        x,
                        y,
                        h,
                        top_inset(parent),
                        bounds.size.height,
                        flipped,
                    );
                    let frame = NSRect::new(NSPoint::new(left, top), NSSize::new(w, h));
                    let _: () = msg_send![child, setFrame: frame];
                }
            });
        });
    }

    /// Where the page really is, for the check that runs on a real Mac: how far its top left corner
    /// is from the top left of the part of the window that the title bar leaves free, and the size
    /// of that part.
    #[doc(hidden)]
    pub async fn measure(view: &Webview) -> anyhow::Result<(f64, f64, f64, f64)> {
        let (tx, rx) = oneshot::channel();
        view.with_webview(move |w| {
            let Some(v) = held(w.inner() as *mut AnyObject) else {
                return;
            };
            // SAFETY: a live view in a window, on the main thread.
            unsafe {
                let v: &AnyObject = &v.0;
                let window: *mut AnyObject = msg_send![v, window];
                if window.is_null() {
                    return;
                }
                let free: NSRect = msg_send![window, contentLayoutRect];
                let bounds: NSRect = msg_send![v, bounds];
                let nowhere: *mut AnyObject = std::ptr::null_mut();
                let r: NSRect = msg_send![v, convertRect: bounds, toView: nowhere];
                let _ = tx.send((
                    r.origin.x - free.origin.x,
                    (free.origin.y + free.size.height) - (r.origin.y + r.size.height),
                    free.size.width,
                    free.size.height,
                ));
            }
        })?;
        Ok(tokio::time::timeout(Duration::from_secs(5), rx).await??)
    }

    /// A frame of a page, and the address it shows.
    pub struct Frame {
        info: Held,
        pub url: String,
    }

    unsafe fn walk(node: *mut AnyObject, top: bool, out: &mut Vec<Frame>) {
        if node.is_null() || out.len() >= 40 {
            return;
        }
        let node: &AnyObject = &*node;
        // The node is the frame's description in some versions, and has one in others.
        let has: bool = msg_send![node, respondsToSelector: sel!(info)];
        let info: *mut AnyObject = if has {
            msg_send![node, info]
        } else {
            node as *const AnyObject as *mut AnyObject
        };
        if !top && !info.is_null() {
            let request: *mut AnyObject = msg_send![info, request];
            let mut url = String::new();
            if !request.is_null() {
                let u: *mut AnyObject = msg_send![request, URL];
                if !u.is_null() {
                    let s: *mut NSString = msg_send![u, absoluteString];
                    if let Some(s) = s.as_ref() {
                        url = s.to_string();
                    }
                }
            }
            if let Some(info) = held(info) {
                out.push(Frame { info, url });
            }
        }
        let kids: *mut NSArray<AnyObject> = msg_send![node, childFrames];
        if kids.is_null() {
            return;
        }
        let count: usize = msg_send![kids, count];
        for i in 0..count {
            let kid: *mut AnyObject = msg_send![kids, objectAtIndex: i];
            walk(kid, false, out);
        }
    }

    /// Every frame inside the page, at any depth and of any site. Empty when this version of macOS
    /// can't tell.
    pub async fn frames(view: &Webview) -> Vec<Frame> {
        let (tx, rx) = oneshot::channel::<Vec<Frame>>();
        let sent = view.with_webview(move |w| {
            let Some(v) = held(w.inner() as *mut AnyObject) else {
                return;
            };
            // SAFETY: a live WKWebView on the main thread; the block is copied by the call.
            unsafe {
                let v: &AnyObject = &v.0;
                let can: bool = msg_send![v, respondsToSelector: sel!(_frames:)];
                if !can {
                    return;
                }
                let tx = Mutex::new(Some(tx));
                let done = RcBlock::new(move |node: *mut AnyObject| {
                    let mut out = vec![];
                    walk(node, true, &mut out);
                    if let Some(tx) = tx.lock().unwrap().take() {
                        let _ = tx.send(out);
                    }
                });
                let _: () = msg_send![v, _frames: &*done];
            }
        });
        if sent.is_err() {
            return vec![];
        }
        tokio::time::timeout(Duration::from_secs(4), rx)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default()
    }

    /// Run a script in one frame and read the string it returns.
    pub async fn eval_in_frame(
        view: &Webview,
        frame: &Frame,
        js: String,
    ) -> anyhow::Result<String> {
        let (tx, rx) = oneshot::channel::<anyhow::Result<String>>();
        let info = Held(frame.info.0.clone());
        view.with_webview(move |w| {
            let info = info;
            let Some(v) = held(w.inner() as *mut AnyObject) else {
                return;
            };
            // SAFETY: live objects on the main thread; the block is copied by the call.
            unsafe {
                let v: &AnyObject = &v.0;
                let Some(world) = AnyClass::get(c"WKContentWorld") else {
                    return;
                };
                let world: *mut AnyObject = msg_send![world, pageWorld];
                let js = NSString::from_str(&js);
                let tx = Mutex::new(Some(tx));
                let done = RcBlock::new(move |out: *mut AnyObject, err: *mut AnyObject| {
                    let Some(tx) = tx.lock().unwrap().take() else {
                        return;
                    };
                    let answer = if !err.is_null() || out.is_null() {
                        Err(anyhow::anyhow!("the frame did not answer"))
                    } else {
                        let text: *mut NSString = msg_send![out, description];
                        text.as_ref()
                            .map(|t| t.to_string())
                            .ok_or_else(|| anyhow::anyhow!("the frame did not answer"))
                    };
                    let _ = tx.send(answer);
                });
                let _: () = msg_send![
                    v,
                    evaluateJavaScript: &*js,
                    inFrame: &*info.0,
                    inContentWorld: world,
                    completionHandler: &*done
                ];
            }
        })?;
        tokio::time::timeout(Duration::from_secs(6), rx)
            .await
            .map_err(|_| anyhow::anyhow!("the frame did not answer"))??
    }

    /// An NSImage as JPEG bytes.
    unsafe fn jpeg(image: &AnyObject) -> Option<Vec<u8>> {
        let tiff: *mut NSData = msg_send![image, TIFFRepresentation];
        let tiff = tiff.as_ref()?;
        let class = AnyClass::get(c"NSBitmapImageRep")?;
        let rep: *mut AnyObject = msg_send![class, imageRepWithData: tiff];
        let rep = rep.as_ref()?;
        const JPEG: usize = 3;
        let none = NSDictionary::<NSString, AnyObject>::new();
        let data: *mut NSData = msg_send![rep, representationUsingType: JPEG, properties: &*none];
        let data = data.as_ref()?;
        let len: usize = msg_send![data, length];
        let bytes: Option<NonNull<u8>> =
            NonNull::new(msg_send![data, bytes]).map(|p: NonNull<std::ffi::c_void>| p.cast());
        // SAFETY: `bytes` points at `length` readable bytes while `data` lives.
        bytes.map(|p| std::slice::from_raw_parts(p.as_ptr(), len).to_vec())
    }

    pub fn picture(w: PlatformWebview, tx: Send1<Picture>) {
        let Some(v) = held(w.inner() as *mut AnyObject) else {
            let _ = tx.send(Err(anyhow::anyhow!("the page is gone")));
            return;
        };
        // SAFETY: a live WKWebView on the main thread; the block is copied by the call.
        unsafe {
            let v: &AnyObject = &v.0;
            let tx = Mutex::new(Some(tx));
            let done = RcBlock::new(move |image: *mut AnyObject, _err: *mut AnyObject| {
                let Some(tx) = tx.lock().unwrap().take() else {
                    return;
                };
                let _ = tx.send(
                    image
                        .as_ref()
                        .and_then(|i| jpeg(i))
                        .map(|bytes| Picture {
                            mime: "image/jpeg",
                            bytes,
                        })
                        .ok_or_else(|| anyhow::anyhow!("the page could not be captured")),
                );
            });
            let config: *mut AnyObject = std::ptr::null_mut();
            let _: () =
                msg_send![v, takeSnapshotWithConfiguration: config, completionHandler: &*done];
        }
    }
}

#[cfg(target_os = "linux")]
mod sys {
    use tauri::webview::PlatformWebview;
    use webkit2gtk::{SnapshotOptions, SnapshotRegion, WebViewExt};

    use super::{Picture, Send1};

    fn png(surface: cairo::Surface) -> anyhow::Result<Picture> {
        let image = cairo::ImageSurface::try_from(surface)
            .map_err(|_| anyhow::anyhow!("the page could not be captured"))?;
        let mut bytes = Vec::new();
        image.write_to_png(&mut bytes)?;
        Ok(Picture {
            mime: "image/png",
            bytes,
        })
    }

    pub fn picture(w: PlatformWebview, tx: Send1<Picture>) {
        w.inner().snapshot(
            SnapshotRegion::Visible,
            SnapshotOptions::NONE,
            None::<&gtk::gio::Cancellable>,
            move |r| {
                let _ = tx.send(r.map_err(anyhow::Error::from).and_then(png));
            },
        );
    }
}

#[cfg(windows)]
mod sys {
    use tauri::webview::PlatformWebview;
    use webview2_com::CapturePreviewCompletedHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG;
    use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};
    use windows::Win32::UI::Shell::SHCreateMemStream;

    use super::{Picture, Send1};

    unsafe fn all(stream: &IStream) -> anyhow::Result<Vec<u8>> {
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut out = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut got = 0u32;
            stream
                .Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut got))
                .ok()?;
            if got == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&buf[..got as usize]);
        }
    }

    pub fn picture(w: PlatformWebview, tx: Send1<Picture>) {
        let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(tx)));
        let done = slot.clone();
        let answer = move |r: anyhow::Result<Picture>| {
            if let Some(tx) = done.lock().unwrap().take() {
                let _ = tx.send(r);
            }
        };
        let fail = answer.clone();
        // SAFETY: COM calls on the web view's own thread, with objects that outlive them.
        let started = unsafe {
            (|| -> anyhow::Result<()> {
                let core = w.controller().CoreWebView2()?;
                let stream = SHCreateMemStream(None)
                    .ok_or_else(|| anyhow::anyhow!("no memory for the picture"))?;
                let read = stream.clone();
                let handler = CapturePreviewCompletedHandler::create(Box::new(move |hr| {
                    answer(
                        hr.map_err(anyhow::Error::from)
                            .and_then(|_| all(&read))
                            .map(|bytes| Picture {
                                mime: "image/jpeg",
                                bytes,
                            }),
                    );
                    Ok(())
                }));
                core.CapturePreview(
                    COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG,
                    &stream,
                    &handler,
                )?;
                Ok(())
            })()
        };
        if let Err(e) = started {
            fail(Err(e));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::origin_in_view;

    #[test]
    fn the_page_is_moved_down_by_the_title_bar() {
        // A box 120 px down the app's page, with a 28 pt title bar over the view.
        assert_eq!(
            origin_in_view(40.0, 120.0, 500.0, 28.0, 800.0, true),
            (40.0, 148.0)
        );
        // Full screen: no title bar, nothing to add.
        assert_eq!(
            origin_in_view(40.0, 120.0, 500.0, 0.0, 800.0, true),
            (40.0, 120.0)
        );
        // Views that count from the bottom end up in the same place.
        assert_eq!(
            origin_in_view(40.0, 120.0, 500.0, 28.0, 800.0, false),
            (40.0, 800.0 - 148.0 - 500.0)
        );
    }
}
