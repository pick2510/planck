//! Settings kept between runs: a small JSON file in the platform's configuration folder. Reading never fails (a
//! missing or broken file gives the defaults); unknown keys are kept, so an older planck doesn't drop a newer one's.

use std::path::{Path, PathBuf};

use planck_thermogram::{Palette, Unit};
use serde_json::{Map, Value};

/// The viewer's saved settings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Prefs {
    /// `system`, `light` or `dark`; `None` until chosen.
    pub theme: Option<String>,
    /// The ribbon shows only its tabs; `None` until chosen.
    pub ribbon_minimized: Option<bool>,
    /// The inspector pane is shown; `None` until chosen.
    pub inspector: Option<bool>,
    /// The folder strip is shown; `None` until chosen.
    pub strip: Option<bool>,
    /// The tool pane is shown; `None` until chosen.
    pub tools: Option<bool>,
    /// The uncertainty tools are shown (the ribbon's Uncertainty groups, the ± column); `None` until chosen (off).
    pub uncertainty: Option<bool>,
    /// The last palette chosen (an id `view.palette` takes); `None` until chosen.
    pub palette: Option<String>,
    /// The last unit chosen (`c`, `f` or `k`); `None` until chosen.
    pub unit: Option<String>,
    /// The palette's colours last chosen (0 smooth, else 2 to 64); `None` until chosen.
    pub colours: Option<u8>,
    /// Temperatures below / above these (°C) transparent, `Some(None)` off; `None` until chosen.
    pub transparent_below: Option<Option<f32>>,
    pub transparent_above: Option<Option<f32>>,
    /// The inspector's cards hidden from the View tab, by name; `None` until chosen.
    pub hidden_cards: Option<Vec<String>>,
    /// The report page for files without a layout of their own (`report.setDefault`), `Some(None)` the built-in
    /// one; `None` until chosen.
    pub report_template: Option<Option<crate::report::Layout>>,
    /// Everything else in the file, written back as read.
    other: Map<String, Value>,
    /// Why the file could not be read (too large, no permission): saving would lose what it holds, so it is
    /// refused.
    unread: Option<String>,
}

const RIBBON_MINIMIZED: &str = "ribbonMinimized";
const INSPECTOR: &str = "inspector";
const STRIP: &str = "folderStrip";
const TOOLS: &str = "toolPane";
const UNCERTAINTY: &str = "uncertainty";
const PALETTE: &str = "palette";
const UNIT: &str = "unit";
const COLOURS: &str = "colours";
const HIDDEN_CARDS: &str = "hiddenCards";
const TRANSPARENT_BELOW: &str = "transparentBelow";
const TRANSPARENT_ABOVE: &str = "transparentAbove";
const REPORT_TEMPLATE: &str = "reportTemplate";

/// Largest settings file read; anything bigger is ignored as broken.
pub const MAX_BYTES: u64 = 64 * 1024;

impl Prefs {
    /// Settings that could not be read (`why`): the defaults, and saving is refused so what is kept isn't lost.
    pub fn unreadable(why: impl Into<String>) -> Self {
        Self { unread: Some(why.into()), ..Self::default() }
    }

    /// Why the file could not be read, if it couldn't: saving it is refused.
    pub fn unread(&self) -> Option<&str> {
        self.unread.as_deref()
    }

    /// The settings in `path`; the defaults if it is missing, too large or not a JSON object.
    pub fn load(path: &Path) -> Self {
        use std::io::Read;
        // Missing: the defaults, and a save creates it. Anything else that stops reading it: not overwritten.
        let meta = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(e) => return Self { unread: Some(format!("could not be read ({e})")), ..Self::default() },
        };
        if !meta.is_file() {
            return Self::default();
        }
        // Read at most one byte past the limit, whatever the size said a moment ago.
        let mut bytes = Vec::new();
        let read = std::fs::File::open(path).and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes));
        if let Err(e) = read {
            return Self { unread: Some(format!("could not be read ({e})")), ..Self::default() };
        }
        Self::from_text(&bytes)
    }

    /// The settings in the text of a settings file (from a browser's storage, where there is no file): the defaults
    /// if it is too large or not a JSON object.
    pub fn from_text(bytes: &[u8]) -> Self {
        if bytes.len() as u64 > MAX_BYTES {
            return Self { unread: Some(format!("is larger than {} KiB", MAX_BYTES / 1024)), ..Self::default() };
        }
        // A broken file is replaced on the next save: nothing in it can be kept.
        let Ok(Value::Object(mut other)) = serde_json::from_slice(bytes) else {
            return Self::default();
        };
        let theme = match other.remove("theme") {
            Some(Value::String(s)) if matches!(s.as_str(), "system" | "light" | "dark") => Some(s),
            _ => None,
        };
        let mut flag = |key: &str| match other.remove(key) {
            Some(Value::Bool(b)) => Some(b),
            Some(v) => {
                // Kept as it was, though not understood.
                other.insert(key.to_owned(), v);
                None
            }
            None => None,
        };
        let ribbon_minimized = flag(RIBBON_MINIMIZED);
        let inspector = flag(INSPECTOR);
        let strip = flag(STRIP);
        let tools = flag(TOOLS);
        let uncertainty = flag(UNCERTAINTY);
        // A value this planck doesn't understand is kept as it was.
        let mut take = |key: &str, ok: &dyn Fn(&Value) -> bool| match other.remove(key) {
            Some(v) if ok(&v) => Some(v),
            Some(v) => {
                other.insert(key.to_owned(), v);
                None
            }
            None => None,
        };
        let as_text = |v: Value| v.as_str().map(str::to_owned);
        let palette = take(PALETTE, &|v| v.as_str().and_then(Palette::parse).is_some()).and_then(as_text);
        let unit = take(UNIT, &|v| v.as_str().and_then(Unit::parse).is_some()).and_then(as_text);
        let colours_ok = |n: u64| n == 0 || (2..=planck_thermogram::palette::MAX_COLOURS as u64).contains(&n);
        #[allow(clippy::cast_possible_truncation)] // checked: at most 64
        let colours = take(COLOURS, &|v| v.as_u64().is_some_and(colours_ok)).and_then(|v| v.as_u64()).map(|n| n as u8);
        // Both or one, as the view takes them: a pair that would leave nothing is dropped (kept in the file).
        #[allow(clippy::cast_possible_truncation)] // a temperature; too large becomes infinite and is refused
        let temperature = |v: &Value| v.as_f64().map(|v| v as f32).filter(|v| v.is_finite());
        // A temperature, or null for off.
        let below = take(TRANSPARENT_BELOW, &|v| v.is_null() || temperature(v).is_some());
        let above = take(TRANSPARENT_ABOVE, &|v| v.is_null() || temperature(v).is_some());
        let hidden_cards = take(HIDDEN_CARDS, &|v| v.as_array().is_some_and(|a| a.iter().all(Value::is_string)))
            .and_then(|v| v.as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect()));
        // A layout this planck can't read (a newer one's) is kept as it was.
        let report_template =
            take(REPORT_TEMPLATE, &|v| v.is_null() || crate::report::Layout::from_json(v).is_ok()).map(|v| crate::report::Layout::from_json(&v).ok());
        let read = |v: &Option<Value>| v.as_ref().map(temperature);
        let (mut transparent_below, mut transparent_above) = (read(&below), read(&above));
        if let (Some(Some(b)), Some(Some(a)), Some(vb), Some(va)) = (transparent_below, transparent_above, below, above)
            && b >= a
        {
            other.insert(TRANSPARENT_BELOW.to_owned(), vb);
            other.insert(TRANSPARENT_ABOVE.to_owned(), va);
            (transparent_below, transparent_above) = (None, None);
        }
        Self {
            theme,
            ribbon_minimized,
            inspector,
            strip,
            tools,
            uncertainty,
            palette,
            unit,
            colours,
            transparent_below,
            transparent_above,
            hidden_cards,
            report_template,
            other,
            unread: None,
        }
    }

    /// The text of the settings file (also what a browser keeps): readable JSON when it fits, compact when only
    /// that fits, never more than [`Prefs::from_text`] reads back. Refused when the settings couldn't be read.
    pub fn to_text(&self) -> Result<String, String> {
        if let Some(why) = &self.unread {
            return Err(format!("the settings {why}"));
        }
        let mut map = self.other.clone();
        if let Some(t) = &self.theme {
            map.insert("theme".to_owned(), Value::String(t.clone()));
        }
        for (key, value) in [
            (RIBBON_MINIMIZED, self.ribbon_minimized),
            (INSPECTOR, self.inspector),
            (STRIP, self.strip),
            (TOOLS, self.tools),
            (UNCERTAINTY, self.uncertainty),
        ] {
            if let Some(v) = value {
                map.insert(key.to_owned(), Value::Bool(v));
            }
        }
        for (key, value) in [(PALETTE, &self.palette), (UNIT, &self.unit)] {
            if let Some(v) = value {
                map.insert(key.to_owned(), Value::String(v.clone()));
            }
        }
        if let Some(n) = self.colours {
            map.insert(COLOURS.to_owned(), Value::from(n));
        }
        for (key, value) in [(TRANSPARENT_BELOW, self.transparent_below), (TRANSPARENT_ABOVE, self.transparent_above)] {
            // As short as the f32 it is (15.1, not 15.100000381469727); null for off.
            if let Some(v) = value {
                map.insert(key.to_owned(), v.and_then(|v| format!("{v}").parse::<f64>().ok()).map_or(Value::Null, Value::from));
            }
        }
        if let Some(cards) = &self.hidden_cards {
            map.insert(HIDDEN_CARDS.to_owned(), Value::Array(cards.iter().cloned().map(Value::String).collect()));
        }
        if let Some(l) = &self.report_template {
            map.insert(REPORT_TEMPLATE.to_owned(), l.as_ref().map_or(Value::Null, crate::report::Layout::to_json));
        }
        // Readable when it fits; compact when only that fits; never more than `load` reads back.
        let map = Value::Object(map);
        let pretty = serde_json::to_string_pretty(&map).map_err(|e| e.to_string())? + "\n";
        let text = if pretty.len() as u64 <= MAX_BYTES { pretty } else { serde_json::to_string(&map).map_err(|e| e.to_string())? + "\n" };
        if text.len() as u64 > MAX_BYTES {
            return Err(format!("the settings would be larger than {} KiB", MAX_BYTES / 1024));
        }
        Ok(text)
    }

    /// Writes the settings to `path` (through a temporary file of its own, so a crash or another planck saving at
    /// the same time never leaves a half-written file), creating its folder. A link is followed: the file it points
    /// to is replaced, not the link.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(why) = &self.unread {
            return Err(format!("{} {why}; not overwritten", path.display()));
        }
        let path = &resolve(path)?;
        let text = self.to_text().map_err(|e| format!("{e}; {} not changed", path.display()))?;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        // WebAssembly has no process ids (asking panics); one program runs there, and the count tells its saves apart.
        let pid = if cfg!(target_arch = "wasm32") { 0 } else { std::process::id() };
        name.push(format!(".{pid}-{n}.tmp"));
        let tmp = path.with_file_name(name);
        // The new file keeps the old one's permissions (a private file stays private). The temporary file is
        // private from its creation, so the settings are never readable by others while it is written.
        let keep = |tmp: &Path| match std::fs::metadata(path) {
            // WebAssembly (WASI) has no permissions to keep; setting them fails there.
            _ if cfg!(target_arch = "wasm32") => Ok(()),
            Ok(m) => std::fs::set_permissions(tmp, m.permissions()),
            Err(_) => Ok(()),
        };
        let write = |tmp: &Path| -> std::io::Result<()> {
            use std::io::Write;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut f = options.open(tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()
        };
        let written = write(&tmp)
            .and_then(|()| keep(&tmp))
            .map_err(|e| format!("{}: {e}", tmp.display()))
            .and_then(|()| std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display())));
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written
    }

    /// Where the viewer keeps its settings: `planck/prefs.json` in the configuration folder (`$XDG_CONFIG_HOME` or
    /// `~/.config` on Linux, `~/Library/Application Support` on macOS, `%APPDATA%` on Windows). `None` if the
    /// platform names none.
    pub fn default_path() -> Option<PathBuf> {
        let abs = |v: std::ffi::OsString| Some(PathBuf::from(v)).filter(|p| p.is_absolute());
        let home = || std::env::var_os("HOME").and_then(abs);
        let base = if cfg!(windows) {
            std::env::var_os("APPDATA").and_then(abs)
        } else if cfg!(target_os = "macos") {
            home().map(|h| h.join("Library").join("Application Support"))
        } else {
            std::env::var_os("XDG_CONFIG_HOME").and_then(abs).or_else(|| home().map(|h| h.join(".config")))
        };
        base.map(|b| b.join("planck").join("prefs.json"))
    }
}

/// The file `path` names: links followed, so saving replaces what a link points to and keeps the link. A link
/// whose target is missing is followed too (the target is created); a path that doesn't exist yet is itself.
fn resolve(path: &Path) -> Result<PathBuf, String> {
    let mut at = path.to_path_buf();
    // Eight links deep at most (each pass follows one; the last checks where they led): a loop is an error.
    for _ in 0..=8 {
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => {
                let target = std::fs::read_link(&at).map_err(|e| format!("{}: {e}", at.display()))?;
                at = match at.parent() {
                    Some(dir) if target.is_relative() => dir.join(target),
                    _ => target,
                };
            }
            _ => return Ok(at),
        }
    }
    Err(format!("{}: too many links", path.display()))
}
