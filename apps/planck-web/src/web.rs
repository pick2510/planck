//! The browser's side: the canvas, the file picker, dropped files, downloads and the settings' storage.

use std::cell::RefCell;
use std::rc::Rc;

use eframe::egui;
use eframe::wasm_bindgen::JsCast;
use planck_engine::Prefs;
use planck_ui_egui::{App, SettingsStore, Start};

/// The canvas in `index.html`.
const CANVAS: &str = "planck_canvas";
/// Where the settings are kept in the browser's storage.
const SETTINGS_KEY: &str = "planck.settings";

pub fn start() {
    wasm_bindgen_futures::spawn_local(async {
        let Some(document) = web_sys::window().and_then(|w| w.document()) else { return };
        let Some(canvas) = document.get_element_by_id(CANVAS).and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok()) else {
            return;
        };
        let start = Start { store: Some(Box::new(BrowserStore)), browser: true, ..Start::default() };
        let result = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|cc| Ok(Box::new(WebApp { app: App::new(start), inbox: Rc::default(), ctx: cc.egui_ctx.clone() }))),
            )
            .await;
        // Started: the loading note goes; failed: it says why.
        if let Some(note) = document.get_element_by_id("planck_loading") {
            match result {
                Ok(()) => note.remove(),
                Err(e) => note.set_text_content(Some(&format!("planck could not start in this browser: {e:?}"))),
            }
        }
    });
}

/// Files with their names, as the browser read them.
type Files = Vec<(String, Vec<u8>)>;

/// The viewer, with the files the browser has read for it.
struct WebApp {
    app: App,
    /// Files read (picked or dropped), waiting for the next frame.
    inbox: Rc<RefCell<Files>>,
    ctx: egui::Context,
}

impl eframe::App for WebApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // Dropped files are read by the browser, asynchronously.
        let dropped = ui.ctx().input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            let (inbox, ctx) = (Rc::clone(&self.inbox), self.ctx.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let mut files = Vec::new();
                for f in &dropped {
                    let name = f.path().to_string_lossy().into_owned();
                    if let Ok(bytes) = f.bytes_async().await {
                        files.push((name, bytes));
                    }
                }
                inbox.borrow_mut().push_batch(files);
                ctx.request_repaint();
            });
        }
        let batch = self.inbox.borrow_mut().take_batch();
        if !batch.is_empty() {
            self.app.open_files(batch);
        }
        self.app.ui(ui, frame);
        if self.app.take_open_request() {
            self.pick();
        }
        for d in self.app.take_downloads() {
            if let Err(e) = download(&d.name, &d.bytes) {
                log(&format!("planck: could not save {}: {e}", d.name));
            }
        }
    }
}

impl WebApp {
    /// Shows the browser's file picker; the files chosen open together.
    fn pick(&self) {
        let (inbox, ctx) = (Rc::clone(&self.inbox), self.ctx.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let picked = rfd::AsyncFileDialog::new().add_filter("Thermograms", planck_thermogram::EXTENSIONS).pick_files().await;
            let mut files = Vec::new();
            for f in picked.unwrap_or_default() {
                files.push((f.file_name(), f.read().await));
            }
            inbox.borrow_mut().push_batch(files);
            ctx.request_repaint();
        });
    }
}

/// One batch of files given together (the last one wins when several arrive before a frame).
trait Batch {
    fn push_batch(&mut self, files: Files);
    fn take_batch(&mut self) -> Files;
}

impl Batch for Files {
    fn push_batch(&mut self, files: Files) {
        if !files.is_empty() {
            *self = files;
        }
    }

    fn take_batch(&mut self) -> Files {
        std::mem::take(self)
    }
}

/// Hands bytes to the browser as a download named `name`.
fn download(name: &str, bytes: &[u8]) -> Result<(), String> {
    let js = |e: eframe::wasm_bindgen::JsValue| format!("{e:?}");
    let document = web_sys::window().and_then(|w| w.document()).ok_or("no document")?;
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let blob = web_sys::Blob::new_with_u8_array_sequence(&parts).map_err(js)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(js)?;
    let a: web_sys::HtmlAnchorElement = document.create_element("a").map_err(js)?.dyn_into().map_err(|_| "not a link".to_owned())?;
    a.set_href(&url);
    a.set_download(name);
    a.click();
    web_sys::Url::revoke_object_url(&url).map_err(js)
}

fn log(text: &str) {
    web_sys::console::error_1(&text.into());
}

/// The settings in the browser's storage for this site: the same text as the desktop's settings file.
struct BrowserStore;

fn storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

impl SettingsStore for BrowserStore {
    fn load(&self) -> Prefs {
        let text = storage().and_then(|s| s.get_item(SETTINGS_KEY).ok().flatten()).unwrap_or_default();
        if text.is_empty() { Prefs::default() } else { Prefs::from_text(text.as_bytes()) }
    }

    fn save(&self, prefs: &Prefs) -> Result<(), String> {
        let text = prefs.to_text()?;
        storage()
            .ok_or("the browser keeps no settings for this page")?
            .set_item(SETTINGS_KEY, &text)
            .map_err(|_| "the browser refused to keep the settings".to_owned())
    }
}
