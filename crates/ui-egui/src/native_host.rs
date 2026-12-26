//! The bridge to the Android and iOS apps (`mobile/`), which show the web build in a system web
//! view. A web view has no downloads, print dialog or "Open with", so those go through here.
//!
//! The app posts JSON strings to the shell's message port:
//!
//! - `{"type":"ready"}`: listening; the shell may now send files.
//! - `{"type":"begin","id","kind","name","mime"}`, then any number of `{"type":"chunk","id","data"}`
//!   (base64), then `{"type":"end","id"}`: a file to `save` or `print`.
//!
//! The shell answers with a `pdfcraft-native` event on `window`, whose `detail` is a JSON string:
//!
//! - `{"type":"open","url","name"}`: open the document at `url` (same origin).
//! - `{"type":"result","id","status","error"}`: what became of a file: `saved`, `cancelled` or
//!   `failed`.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

/// What the shell does with a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) enum Kind {
    Save,
    Print,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Save => "save",
            Self::Print => "print",
        }
    }
}

/// How a save ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Saved,
    Cancelled,
    Failed(String),
}

/// A message from the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) enum FromShell {
    Open { url: String, name: String },
    Result { id: u64, outcome: Outcome },
}

/// Bytes per message, a multiple of 3 so only the last chunk has base64 padding. Web views copy
/// each message several times, so a large document isn't sent as one string.
const CHUNK: usize = 3 << 18;

/// The messages that hand `bytes` to the shell, made one at a time.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn messages<'a>(id: u64, kind: Kind, name: &str, bytes: &'a [u8]) -> impl Iterator<Item = String> + 'a {
    use base64::Engine as _;
    let begin = serde_json::json!({ "type": "begin", "id": id, "kind": kind.name(), "name": name, "mime": mime(name) }).to_string();
    let chunks = bytes
        .chunks(CHUNK)
        .map(move |c| serde_json::json!({ "type": "chunk", "id": id, "data": base64::engine::general_purpose::STANDARD.encode(c) }).to_string());
    std::iter::once(begin).chain(chunks).chain(std::iter::once_with(move || serde_json::json!({ "type": "end", "id": id }).to_string()))
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn parse(detail: &str) -> Option<FromShell> {
    let v: serde_json::Value = serde_json::from_str(detail).ok()?;
    let text = |key: &str| v.get(key).and_then(serde_json::Value::as_str);
    match text("type")? {
        "open" => Some(FromShell::Open {
            url: text("url")?.to_string(),
            name: text("name").filter(|n| !n.trim().is_empty()).unwrap_or("document.pdf").to_string(),
        }),
        "result" => Some(FromShell::Result {
            id: v.get("id")?.as_u64()?,
            outcome: match text("status")? {
                "saved" => Outcome::Saved,
                "cancelled" => Outcome::Cancelled,
                _ => Outcome::Failed(text("error").unwrap_or("unknown error").to_string()),
            },
        }),
        _ => None,
    }
}

fn mime(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "tif" | "tiff" => "image/tiff",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "json" => "application/json",
        "xml" => "text/xml",
        "rtf" => "application/rtf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

#[cfg(target_arch = "wasm32")]
pub(crate) use web::{PendingSave, send, take_results};
#[cfg(target_arch = "wasm32")]
pub use web::{available, connect, touch_screen};

#[cfg(target_arch = "wasm32")]
mod web {
    use super::{FromShell, Kind, Outcome, messages, parse};
    use std::cell::{Cell, RefCell};
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};

    /// A document handed to the shell, unsaved until the shell says it was written.
    pub(crate) struct PendingSave {
        pub request: u64,
        pub doc: pdfcraft_engine::DocId,
        /// The document's edit generation when its bytes were taken.
        pub generation: u64,
        pub name: String,
        pub bytes: std::sync::Arc<Vec<u8>>,
        pub after: Box<dyn FnOnce(&mut crate::PdfCraftApp) + Send>,
    }

    thread_local! {
        static NEXT: Cell<u64> = const { Cell::new(1) };
        /// Names of files sent and not yet answered.
        static SENT: RefCell<std::collections::HashMap<u64, String>> = RefCell::new(std::collections::HashMap::new());
        static RESULTS: RefCell<Vec<(u64, String, Outcome)>> = const { RefCell::new(Vec::new()) };
    }

    fn get(object: &JsValue, key: &str) -> Option<JsValue> {
        js_sys::Reflect::get(object, &JsValue::from_str(key)).ok().filter(|v| !v.is_undefined() && !v.is_null())
    }

    /// The shell's message port: `PdfCraftNative` on Android, a WebKit message handler on iOS.
    fn port() -> Option<JsValue> {
        let window: JsValue = web_sys::window()?.into();
        get(&window, "PdfCraftNative")
            .or_else(|| get(&window, "webkit").and_then(|w| get(&w, "messageHandlers")).and_then(|h| get(&h, "pdfcraftNative")))
    }

    fn post(port: &JsValue, message: &str) -> Result<(), String> {
        let f: js_sys::Function = get(port, "postMessage").and_then(|f| f.dyn_into().ok()).ok_or("the app can't receive files")?;
        f.call1(port, &JsValue::from_str(message)).map(|_| ()).map_err(|e| format!("{e:?}"))
    }

    /// Whether PdfCraft runs inside its Android or iOS app.
    pub fn available() -> bool {
        port().is_some()
    }

    /// Whether the main pointer is a finger (phones and tablets).
    pub fn touch_screen() -> bool {
        web_sys::window().and_then(|w| w.match_media("(pointer: coarse)").ok().flatten()).is_some_and(|m| m.matches())
    }

    /// Hand a file to the shell. The answer arrives through [`take_results`].
    pub(crate) fn send(kind: Kind, name: &str, bytes: &[u8]) -> Result<u64, String> {
        let port = port().ok_or("not running in the app")?;
        let id = NEXT.replace(NEXT.get().wrapping_add(1));
        for message in messages(id, kind, name, bytes) {
            post(&port, &message)?;
        }
        SENT.with(|s| s.borrow_mut().insert(id, name.to_string()));
        Ok(id)
    }

    /// Files the shell has answered for since the last call: request, name and outcome.
    pub(crate) fn take_results() -> Vec<(u64, String, Outcome)> {
        RESULTS.with(|r| std::mem::take(&mut *r.borrow_mut()))
    }

    /// Listen to the shell for as long as the page lives, then tell it the app is ready.
    pub fn connect(inbox: crate::Inbox, failed: crate::FailedInbox, ctx: egui::Context) {
        let (Some(window), Some(port)) = (web_sys::window(), port()) else { return };
        let on_message = Closure::<dyn FnMut(web_sys::CustomEvent)>::new(move |event: web_sys::CustomEvent| {
            match event.detail().as_string().as_deref().and_then(parse) {
                Some(FromShell::Open { url, name }) => {
                    let (inbox, failed, ctx) = (inbox.clone(), failed.clone(), ctx.clone());
                    wasm_bindgen_futures::spawn_local(async move {
                        match fetch(&url).await {
                            Ok(bytes) => {
                                if let Ok(mut q) = inbox.lock() {
                                    q.push((name, bytes));
                                }
                            }
                            Err(e) => {
                                if let Ok(mut q) = failed.lock() {
                                    q.push((name, e));
                                }
                            }
                        }
                        ctx.request_repaint();
                    });
                }
                Some(FromShell::Result { id, outcome }) => {
                    let Some(name) = SENT.with(|s| s.borrow_mut().remove(&id)) else { return };
                    RESULTS.with(|r| r.borrow_mut().push((id, name, outcome)));
                    ctx.request_repaint();
                }
                None => {}
            }
        });
        if window.add_event_listener_with_callback("pdfcraft-native", on_message.as_ref().unchecked_ref()).is_ok() {
            on_message.forget();
            let _ = post(&port, r#"{"type":"ready"}"#);
        }
    }

    async fn fetch(url: &str) -> Result<Vec<u8>, String> {
        let err = |e: JsValue| format!("{e:?}");
        let window = web_sys::window().ok_or("no window")?;
        let response = wasm_bindgen_futures::JsFuture::from(window.fetch_with_str(url)).await.map_err(err)?;
        let response: web_sys::Response = response.dyn_into().map_err(|_| "not a response")?;
        if !response.ok() {
            return Err(format!("HTTP {}", response.status()));
        }
        let buffer = wasm_bindgen_futures::JsFuture::from(response.array_buffer().map_err(err)?).await.map_err(err)?;
        Ok(js_sys::Uint8Array::new(&buffer).to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;

    #[test]
    fn a_file_is_sent_in_chunks_that_join_back_together() {
        let bytes: Vec<u8> = (0..CHUNK * 2 + 5).map(|i| (i % 251) as u8).collect();
        let sent: Vec<serde_json::Value> = messages(7, Kind::Save, "تقرير \"1\".PDF", &bytes).map(|m| serde_json::from_str(&m).unwrap()).collect();
        assert_eq!(sent.len(), 5);
        assert_eq!(sent[0], serde_json::json!({ "type": "begin", "id": 7, "kind": "save", "name": "تقرير \"1\".PDF", "mime": "application/pdf" }));
        assert_eq!(sent[4], serde_json::json!({ "type": "end", "id": 7 }));
        let joined: Vec<u8> =
            sent[1..4].iter().flat_map(|c| base64::engine::general_purpose::STANDARD.decode(c["data"].as_str().unwrap()).unwrap()).collect();
        assert!(joined == bytes);
        assert_eq!(messages(1, Kind::Print, "empty", &[]).count(), 2, "an empty file has no chunks");
    }

    #[test]
    fn answers_are_read_and_nonsense_is_ignored() {
        assert_eq!(
            parse(r#"{"type":"open","url":"incoming/1","name":" "}"#),
            Some(FromShell::Open { url: "incoming/1".into(), name: "document.pdf".into() })
        );
        assert_eq!(parse(r#"{"type":"result","id":3,"status":"saved"}"#), Some(FromShell::Result { id: 3, outcome: Outcome::Saved }));
        assert_eq!(parse(r#"{"type":"result","id":3,"status":"cancelled"}"#), Some(FromShell::Result { id: 3, outcome: Outcome::Cancelled }));
        assert_eq!(
            parse(r#"{"type":"result","id":3,"status":"failed","error":"disk full"}"#),
            Some(FromShell::Result { id: 3, outcome: Outcome::Failed("disk full".into()) })
        );
        for bad in ["", "[]", "{}", r#"{"type":"open"}"#, r#"{"type":"result","id":-1,"status":"saved"}"#, r#"{"type":"other"}"#] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
