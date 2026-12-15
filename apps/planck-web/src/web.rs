//! The browser's side: the canvas, the file picker, dropped files, downloads and the settings' storage.

use std::cell::RefCell;
use std::rc::Rc;

use eframe::egui;
use eframe::wasm_bindgen::closure::Closure;
use eframe::wasm_bindgen::{JsCast, JsValue};
use planck_engine::Prefs;
use planck_thermogram::{EXTENSIONS, MAX_FILE_LEN};
use planck_ui_egui::{App, SettingsStore, Start};

/// The canvas in `index.html`.
const CANVAS: &str = "planck_canvas";
/// Where the settings are kept in the browser's storage.
const SETTINGS_KEY: &str = "planck.settings";
/// Most bytes read from one batch of files given. Each is kept while browsing, and the batch shown stays until a
/// new one opens, with a copy made while each file is read: about three times this at the peak, in a page whose
/// memory never shrinks and whose running out ends it.
const MAX_BATCH: f64 = 512.0 * 1024.0 * 1024.0;
/// How long a download's data stays available to the browser (it starts the download in its own time).
const DOWNLOAD_KEEP_MS: f64 = 60_000.0;

pub fn start() {
    // A panic can't be caught in a browser build: the page says so instead of freezing without a word.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        note("planck_crash", None);
        previous(info);
    }));
    wasm_bindgen_futures::spawn_local(async {
        let Some(document) = web_sys::window().and_then(|w| w.document()) else { return };
        let Some(canvas) = document.get_element_by_id(CANVAS).and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok()) else {
            note("planck_loading", Some("planck could not start: the page has no canvas"));
            return;
        };
        let start = Start { store: Some(Box::new(BrowserStore)), browser: true, ..Start::default() };
        // Closing or reloading the tab with an analysis not saved: the browser asks first (in its own words).
        let unsaved = Rc::new(std::cell::Cell::new(false));
        let warn = Rc::clone(&unsaved);
        let before_unload = Handler::new(move |event: web_sys::Event| {
            if warn.get() {
                event.prevent_default();
                if let Some(e) = event.dyn_ref::<web_sys::BeforeUnloadEvent>() {
                    // Older browsers ask only when this is set to some text (they show their own words).
                    e.set_return_value("unsaved");
                }
            }
        });
        if let Some(w) = web_sys::window() {
            let _ = w.add_event_listener_with_callback("beforeunload", before_unload.as_ref().unchecked_ref());
        }
        // Wanted for as long as the page is open.
        before_unload.forget();
        let result = eframe::WebRunner::new()
            .start(
                canvas,
                eframe::WebOptions::default(),
                Box::new(|cc| {
                    Ok(Box::new(WebApp {
                        app: App::new(start),
                        inbox: Rc::default(),
                        ctx: cc.egui_ctx.clone(),
                        revoke: Vec::new(),
                        picker: None,
                        unsaved,
                    }))
                }),
            )
            .await;
        // Started: the loading note goes; failed: it says why.
        match result {
            Ok(()) => {
                if let Some(e) = document.get_element_by_id("planck_loading") {
                    e.remove();
                }
                // The page's text about planck goes behind the app, out of reach of the pointer, Tab and screen readers.
                if let Some(e) = document.get_element_by_id("planck_about") {
                    let _ = e.set_attribute("inert", "");
                    let _ = e.set_attribute("aria-hidden", "true");
                }
            }
            Err(e) => note("planck_loading", Some(&format!("planck could not start in this browser: {e:?}"))),
        }
    });
}

/// Shows the page's note `id`, with `text` if given.
fn note(id: &str, text: Option<&str>) {
    let Some(e) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id(id)) else { return };
    if let Some(text) = text {
        e.set_text_content(Some(text));
    }
    let _ = e.remove_attribute("hidden");
}

/// What the browser has read for the viewer, waiting for the next frame.
#[derive(Default)]
struct Inbox {
    /// Files given together, from the newest pick or drop.
    files: Option<Vec<(String, Vec<u8>)>>,
    /// The newest pick or drop: an older one still reading stops, and what it read is dropped.
    latest: u64,
    /// What the newest pick or drop has read so far (here, not with the reader, so a newer one frees it at once).
    reading: Vec<(String, Vec<u8>)>,
    /// Files that couldn't be read, and why.
    problems: Vec<String>,
    /// One file picked for the file shown (an emissivity image, a report template), by name, read and waiting to be
    /// used.
    one: Option<(One, String, Vec<u8>)>,
    /// The newest pick of one file: an older one's read, finishing after it, is dropped.
    one_latest: u64,
}

/// What one file picked is for.
#[derive(Debug, Clone, Copy)]
enum One {
    Emissivity,
    Template,
    SensorLog,
    /// A thermogram to compare with the file shown.
    Compare,
}

/// The viewer, with the files the browser has read for it.
struct WebApp {
    app: App,
    inbox: Rc<RefCell<Inbox>>,
    ctx: egui::Context,
    /// Download links to free, with when they were made.
    revoke: Vec<(String, f64)>,
    /// The file picker's input while it is open, and its handler (freed with the next pick).
    picker: Option<(web_sys::HtmlInputElement, Handler)>,
    /// The analysis shown has changes not saved (read by the page's `beforeunload` handler).
    unsaved: Rc<std::cell::Cell<bool>>,
}

/// A page event's handler.
type Handler = Closure<dyn FnMut(web_sys::Event)>;

impl eframe::App for WebApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // Dropped files are read by the browser, asynchronously; too large ones not at all.
        // Read once, also when egui runs this pass again.
        let dropped = if ui.ctx().current_pass_index() == 0 { ui.ctx().input(|i| i.raw.dropped_files.clone()) } else { Vec::new() };
        // Nothing planck opens: said so, and a pick or drop still reading goes on.
        if !dropped.is_empty() && !dropped.iter().any(|f| opens(&f.path().to_string_lossy())) {
            self.inbox.borrow_mut().problems.push(NOTHING.to_owned());
        } else if !dropped.is_empty() {
            let (inbox, ctx) = (Rc::clone(&self.inbox), self.ctx.clone());
            let ticket = begin(&inbox);
            wasm_bindgen_futures::spawn_local(async move {
                let mut problems = Vec::new();
                let mut budget = Budget::default();
                // A thermogram among the files given (its analysis then goes with it, never to the file shown).
                let mut thermogram = false;
                for f in &dropped {
                    let name = f.path().to_string_lossy().into_owned();
                    if !opens(&name) {
                        continue;
                    }
                    thermogram |= !planck_engine::analysis::may_be_sidecar(&name);
                    if !current(&inbox, ticket) {
                        return;
                    }
                    // The size as the browser states it; read first and counted after when it states none.
                    let stated = f.web_file().map(|w| w.size());
                    if let Some(problem) = stated.and_then(|size| budget.take(&name, size)) {
                        problems.push(problem);
                        continue;
                    }
                    match f.bytes_async().await {
                        Ok(bytes) => match stated.is_none().then(|| budget.take(&name, bytes.len() as f64)).flatten() {
                            Some(problem) => problems.push(problem),
                            None => keep(&inbox, ticket, name, bytes),
                        },
                        Err(e) => problems.push(format!("{name}: could not be read ({e})")),
                    }
                }
                deliver(&inbox, ticket, problems, thermogram);
                ctx.request_repaint();
            });
        }
        let (files, problems, one) = {
            let mut inbox = self.inbox.borrow_mut();
            (inbox.files.take(), std::mem::take(&mut inbox.problems), inbox.one.take())
        };
        if let Some(files) = files {
            self.app.open_files(files);
        }
        match one {
            Some((One::Emissivity, name, bytes)) => self.app.import_emissivity(&name, &bytes),
            Some((One::Template, name, bytes)) => self.app.load_report_template(&name, &bytes),
            Some((One::Compare, name, bytes)) => self.app.compare_picked(&name, bytes),
            Some((One::SensorLog, name, bytes)) => {
                self.app.sensor_log_picked(&name, bytes);
            }
            None => {}
        }
        if !problems.is_empty() {
            self.app.report(format!("error: {}", problems.join("; ")));
        }
        self.app.ui(ui, frame);
        // Asked after the frame, so a change made in it counts (a reload may come before the next one).
        self.unsaved.set(self.app.session().unsaved());
        if self.app.take_open_request()
            && let Err(e) = self.pick()
        {
            self.app.report(format!("error: the file picker didn't open: {e}"));
        }
        let one = if self.app.take_emissivity_request() {
            Some(One::Emissivity)
        } else if self.app.take_template_request() {
            Some(One::Template)
        } else if self.app.take_sensor_log_request() {
            Some(One::SensorLog)
        } else if self.app.take_compare_request() {
            Some(One::Compare)
        } else {
            None
        };
        if let Some(what) = one
            && let Err(e) = self.pick_one(what)
        {
            self.app.report(format!("error: the file picker didn't open: {e}"));
        }
        for d in self.app.take_downloads() {
            match download(&d.name, &d.bytes) {
                Ok(url) => self.revoke.push((url, js_sys::Date::now())),
                Err(e) => self.app.report(format!("error: {} wasn't saved: {e}", d.name)),
            }
        }
        let now = js_sys::Date::now();
        self.revoke.retain(|(url, made)| {
            let keep = now - made < DOWNLOAD_KEEP_MS;
            if !keep {
                let _ = web_sys::Url::revoke_object_url(url);
            }
            keep
        });
        if !self.revoke.is_empty() {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(5));
        }
    }
}

/// What a batch of files may still read.
#[derive(Default)]
struct Budget {
    used: f64,
}

impl Budget {
    /// Takes `size` bytes for file `name`; why not, if it is too large alone or with the files before it.
    fn take(&mut self, name: &str, size: f64) -> Option<String> {
        const MB: f64 = 1024.0 * 1024.0;
        // A saved analysis is far smaller than a thermogram may be: refused before it takes the batch's room.
        let limit = if planck_engine::analysis::may_be_sidecar(name) { planck_engine::analysis::MAX_LEN } else { MAX_FILE_LEN };
        if size > limit as f64 {
            return Some(format!("{name} is larger than {:.0} MB", limit as f64 / MB));
        }
        if self.used + size > MAX_BATCH {
            return Some(format!("{name} not read: the files given together may hold at most {:.0} MB", MAX_BATCH / MB));
        }
        self.used += size;
        None
    }
}

/// What a pick or drop with no name planck opens says.
const NOTHING: &str = "none of the files given is of a kind planck opens";

/// Whether planck opens a file of this name (only those are read, as only those are listed in a folder).
/// A thermogram, or an analysis saved for one (`<file>.planck.json`, applied when its file opens, or alone to the
/// file shown).
fn opens(name: &str) -> bool {
    planck_engine::analysis::may_be_sidecar(name)
        || std::path::Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Starts a pick or drop: it is the newest now, and what older ones read or left for the viewer is dropped (the
/// file shown stays until the new one opens).
fn begin(inbox: &RefCell<Inbox>) -> u64 {
    let mut inbox = inbox.borrow_mut();
    inbox.latest += 1;
    inbox.reading = Vec::new();
    inbox.files = None;
    inbox.problems.clear();
    inbox.latest
}

/// Keeps a file the pick or drop `ticket` has read, if it is still the newest.
fn keep(inbox: &RefCell<Inbox>, ticket: u64, name: String, bytes: Vec<u8>) {
    let mut inbox = inbox.borrow_mut();
    if inbox.latest == ticket {
        inbox.reading.push((name, bytes));
    }
}

/// Whether the pick or drop `ticket` is still the newest.
fn current(inbox: &RefCell<Inbox>, ticket: u64) -> bool {
    inbox.borrow().latest == ticket
}

/// Hands what a pick or drop read to the viewer, unless a newer one has started. Files with no thermogram among
/// them still go, so the viewer says so. When thermograms were given but none was read, the analyses given with
/// them are not handed on alone (they would apply to the file shown).
fn deliver(inbox: &RefCell<Inbox>, ticket: u64, mut problems: Vec<String>, thermogram: bool) {
    let mut inbox = inbox.borrow_mut();
    if inbox.latest != ticket {
        return;
    }
    let mut files = std::mem::take(&mut inbox.reading);
    if thermogram && !files.is_empty() && files.iter().all(|(name, _)| planck_engine::analysis::may_be_sidecar(name)) {
        files.clear();
        problems.push("no thermogram given could be read, so the analysis given with it is not applied".to_owned());
    }
    if !files.is_empty() || problems.is_empty() {
        inbox.files = Some(files);
    }
    inbox.problems.extend(problems);
}

fn js(e: JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

impl WebApp {
    /// Shows the browser's file picker; the files chosen open together.
    fn pick(&mut self) -> Result<(), String> {
        let document = web_sys::window().and_then(|w| w.document()).ok_or("no document")?;
        if let Some((old, _)) = self.picker.take() {
            old.remove();
        }
        let input: web_sys::HtmlInputElement = document.create_element("input").map_err(js)?.dyn_into().map_err(|_| "not an input".to_owned())?;
        input.set_type("file");
        input.set_multiple(true);
        input.set_accept(&EXTENSIONS.iter().map(|e| format!(".{e}")).chain([".json".to_owned()]).collect::<Vec<_>>().join(","));
        let (inbox, ctx, input_) = (Rc::clone(&self.inbox), self.ctx.clone(), input.clone());
        // One handler for a choice and for cancelling; it is freed with the next pick.
        let handler = Handler::new(move |event: web_sys::Event| {
            // Out of the page again (it was there so the browser keeps it while the picker is open).
            input_.remove();
            if event.type_() != "change" {
                return;
            }
            let (inbox, ctx, list) = (Rc::clone(&inbox), ctx.clone(), input_.files());
            let names = (0..list.as_ref().map_or(0, web_sys::FileList::length)).filter_map(|i| list.as_ref().and_then(|l| l.get(i)));
            if !names.map(|f| f.name()).any(|n| opens(&n)) {
                inbox.borrow_mut().problems.push(NOTHING.to_owned());
                ctx.request_repaint();
                return;
            }
            let ticket = begin(&inbox);
            wasm_bindgen_futures::spawn_local(async move {
                let mut problems = Vec::new();
                let mut budget = Budget::default();
                // A thermogram among the files given (its analysis then goes with it, never to the file shown).
                let mut thermogram = false;
                for i in 0..list.as_ref().map_or(0, web_sys::FileList::length) {
                    let Some(f) = list.as_ref().and_then(|l| l.get(i)) else { continue };
                    let name = f.name();
                    if !opens(&name) {
                        continue;
                    }
                    thermogram |= !planck_engine::analysis::may_be_sidecar(&name);
                    if !current(&inbox, ticket) {
                        return;
                    }
                    if let Some(problem) = budget.take(&name, f.size()) {
                        problems.push(problem);
                        continue;
                    }
                    match wasm_bindgen_futures::JsFuture::from(f.array_buffer()).await {
                        Ok(buffer) if current(&inbox, ticket) => keep(&inbox, ticket, name, js_sys::Uint8Array::new(&buffer).to_vec()),
                        Ok(_) => return,
                        Err(e) => problems.push(format!("{name}: could not be read ({})", js(e))),
                    }
                }
                deliver(&inbox, ticket, problems, thermogram);
                ctx.request_repaint();
            });
        });
        input.add_event_listener_with_callback("change", handler.as_ref().unchecked_ref()).map_err(js)?;
        input.add_event_listener_with_callback("cancel", handler.as_ref().unchecked_ref()).map_err(js)?;
        // Hidden in the page until a choice is made (some browsers drop a detached input's choice).
        input.set_hidden(true);
        document.body().ok_or("no page body")?.append_child(&input).map_err(js)?;
        input.click();
        self.picker = Some((input, handler));
        Ok(())
    }
}

impl WebApp {
    /// Shows the browser's file picker for one file: an emissivity image (a TIFF, PNG or CSV file), imported for the
    /// file shown (`App::import_emissivity`), a report template, laid out for it (`App::load_report_template`), or a
    /// sensor log, whose columns are chosen next (`App::sensor_log_picked`).
    fn pick_one(&mut self, what: One) -> Result<(), String> {
        let document = web_sys::window().and_then(|w| w.document()).ok_or("no document")?;
        if let Some((old, _)) = self.picker.take() {
            old.remove();
        }
        let input: web_sys::HtmlInputElement = document.create_element("input").map_err(js)?.dyn_into().map_err(|_| "not an input".to_owned())?;
        input.set_type("file");
        let thermograms = EXTENSIONS.iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join(",");
        input.set_accept(match what {
            One::Emissivity => ".tif,.tiff,.png,.csv,.txt",
            One::Template => ".json",
            One::SensorLog => ".csv,.txt,.tsv",
            One::Compare => &thermograms,
        });
        // This pick is the newest: what an older one still reads, or read and left, is not imported.
        let ticket = {
            let mut inbox = self.inbox.borrow_mut();
            inbox.one_latest += 1;
            inbox.one = None;
            inbox.one_latest
        };
        let (inbox, ctx, input_) = (Rc::clone(&self.inbox), self.ctx.clone(), input.clone());
        // One handler for a choice and for cancelling; it is freed with the next pick.
        let handler = Handler::new(move |event: web_sys::Event| {
            input_.remove();
            if event.type_() != "change" {
                return;
            }
            let Some(f) = input_.files().and_then(|l| l.get(0)) else { return };
            let (inbox, ctx) = (Rc::clone(&inbox), ctx.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let name = f.name();
                if f.size() > MAX_FILE_LEN as f64 {
                    inbox.borrow_mut().problems.push(format!("{name} is larger than {} MB", MAX_FILE_LEN / (1024 * 1024)));
                } else {
                    match wasm_bindgen_futures::JsFuture::from(f.array_buffer()).await {
                        Ok(_) if inbox.borrow().one_latest != ticket => {}
                        Ok(buffer) => inbox.borrow_mut().one = Some((what, name, js_sys::Uint8Array::new(&buffer).to_vec())),
                        Err(e) => inbox.borrow_mut().problems.push(format!("{name}: could not be read ({})", js(e))),
                    }
                }
                ctx.request_repaint();
            });
        });
        input.add_event_listener_with_callback("change", handler.as_ref().unchecked_ref()).map_err(js)?;
        input.add_event_listener_with_callback("cancel", handler.as_ref().unchecked_ref()).map_err(js)?;
        // Hidden in the page until a choice is made (some browsers drop a detached input's choice).
        input.set_hidden(true);
        document.body().ok_or("no page body")?.append_child(&input).map_err(js)?;
        input.click();
        self.picker = Some((input, handler));
        Ok(())
    }
}

/// Hands bytes to the browser as a download named `name`; returns the link's address, to free later.
fn download(name: &str, bytes: &[u8]) -> Result<String, String> {
    let document = web_sys::window().and_then(|w| w.document()).ok_or("no document")?;
    let body = document.body().ok_or("no page body")?;
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let blob = web_sys::Blob::new_with_u8_array_sequence(&parts).map_err(js)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(js)?;
    let a: web_sys::HtmlAnchorElement = document.create_element("a").map_err(js)?.dyn_into().map_err(|_| "not a link".to_owned())?;
    a.set_href(&url);
    a.set_download(name);
    // In the page while clicked: some browsers ignore a click on a link that isn't.
    body.append_child(&a).map_err(js)?;
    a.click();
    a.remove();
    Ok(url)
}

/// The settings in the browser's storage for this site: the same text as the desktop's settings file.
struct BrowserStore;

fn storage() -> Option<web_sys::Storage> {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
}

impl SettingsStore for BrowserStore {
    fn load(&self) -> Prefs {
        let Some(storage) = storage() else { return Prefs::default() };
        match storage.get_item(SETTINGS_KEY) {
            // Kept, not overwritten, when it can't be read.
            Err(e) => Prefs::unreadable(format!("could not be read from the browser's storage ({})", js(e))),
            Ok(None) => Prefs::default(),
            // Too large to be planck's (nothing else writes this key): replaced on the next save, which a user can't
            // do by hand in a browser.
            Ok(Some(text)) if text.len() as u64 > planck_engine::prefs::MAX_BYTES => Prefs::default(),
            Ok(Some(text)) => Prefs::from_text(text.as_bytes()),
        }
    }

    fn save(&self, prefs: &Prefs) -> Result<(), String> {
        let text = prefs.to_text()?;
        storage()
            .ok_or("the browser keeps no settings for this page")?
            .set_item(SETTINGS_KEY, &text)
            .map_err(|_| "the browser refused to keep the settings".to_owned())
    }
}
