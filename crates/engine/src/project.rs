//! Analysis projects: a set of thermograms with their analyses, saved as one file (`NAME.planck-project.json`).
//!
//! A project lists its thermograms by path (relative to the project's folder where it can, so a folder moved with
//! its project still opens) and holds each one's analysis exactly as its sidecar would (`analysis.rs`), or `null`
//! for one without. While a project is open, the folder strip lists its files, a file opens with the project's
//! analysis instead of the sidecar beside it, and saving the analysis writes it into the project. The thermograms
//! and their sidecars are never written by it.

use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::analysis::{self, short};
use crate::{Session, file_name};

/// The end of a project's name.
pub const SUFFIX: &str = ".planck-project.json";
/// What a project says it is (`"planck": "project"`), and the version of its layout.
pub const KIND: &str = "project";
pub const VERSION: u64 = 1;
/// The most thermograms a project holds.
pub const MAX_FILES: usize = 10_000;
/// A project larger than this is refused unread, and not written (each analysis may be up to
/// [`analysis::MAX_LEN`]).
pub const MAX_LEN: u64 = 256 << 20;

/// An open project: where it is saved, and its thermograms in order.
#[derive(Debug, Clone)]
pub(crate) struct Project {
    pub path: PathBuf,
    pub files: Vec<Entry>,
    /// The file as last read or written here (length, time changed): one changed since by another window or
    /// `planck-cli` is not written over.
    stamp: Option<Stamp>,
}

type Stamp = (u64, Option<std::time::SystemTime>);

fn stamp(path: &Path) -> Option<Stamp> {
    std::fs::metadata(path).ok().map(|m| seen(&m))
}

fn seen(m: &std::fs::Metadata) -> Stamp {
    (m.len(), m.modified().ok())
}

/// A writer that refuses to grow past [`MAX_LEN`].
struct Capped<'a>(&'a mut Vec<u8>);

impl std::io::Write for Capped<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if (self.0.len() + buf.len()) as u64 >= MAX_LEN {
            return Err(std::io::Error::other("too large"));
        }
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// One thermogram of a project, and its analysis as a sidecar holds it (`None`: none, the file as it is).
#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub path: PathBuf,
    pub analysis: Option<Value>,
}

impl Project {
    /// The thermograms' paths, in order.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.files.iter().map(|e| e.path.clone()).collect()
    }

    /// The entry for `path`, compared with `.` and `..` left out, as the project holds its paths.
    pub fn entry(&self, path: &Path) -> Option<&Entry> {
        let path = key(path);
        self.files.iter().find(|e| e.path == path)
    }

    fn entry_mut(&mut self, path: &Path) -> Option<&mut Entry> {
        let path = key(path);
        self.files.iter_mut().find(|e| e.path == path)
    }

    /// The project as written: each path relative to the project's folder where it can be, with `/` between its
    /// parts.
    fn to_json(&self) -> Value {
        let dir = self.path.parent().unwrap_or(Path::new(""));
        let files: Vec<Value> =
            self.files.iter().map(|e| json!({ "path": written(dir, &e.path), "analysis": e.analysis.clone().unwrap_or(Value::Null) })).collect();
        let mut o = Map::new();
        o.insert("planck".to_owned(), Value::String(KIND.to_owned()));
        o.insert("version".to_owned(), json!(VERSION));
        o.insert("savedBy".to_owned(), Value::String(format!("planck {}", env!("CARGO_PKG_VERSION"))));
        o.insert("files".to_owned(), Value::Array(files));
        Value::Object(o)
    }

    /// Writes the project to its path (under a temporary name first, then renamed over the old one); a large one
    /// without spaces.
    fn write(&mut self) -> Result<(), String> {
        if let Some(seen) = self.stamp
            && stamp(&self.path) != Some(seen)
        {
            return Err(format!(
                "{} changed since planck read it (another window, or planck-cli?); nothing written: open it again (Open project…)",
                file_name(&self.path)
            ));
        }
        let v = self.to_json();
        // Without spaces first, stopping at the limit; with them only when that stays well under it.
        let too_large = || format!("the project would be over {} MiB; not saved", MAX_LEN >> 20);
        let mut text = Vec::new();
        serde_json::to_writer(Capped(&mut text), &v).map_err(|_| too_large())?;
        if (text.len() as u64) < MAX_LEN / 4 {
            let mut pretty = Vec::new();
            if serde_json::to_writer_pretty(Capped(&mut pretty), &v).is_ok() {
                text = pretty;
            }
        }
        text.push(b'\n');
        // The time stamp of what this write made, before another process may write the name again.
        let meta = analysis::write_replacing_seen(&self.path, &text).map_err(|e| format!("cannot save {}: {e}", file_name(&self.path)))?;
        self.stamp = Some(seen(&meta));
        Ok(())
    }

    /// Reads the project at `path` (made absolute): refused unless it is one, of this version, whose thermograms
    /// are named once each, and whose analyses are objects (each checked only when its file opens).
    fn read(path: &Path) -> Result<Project, String> {
        let path = project_path(path);
        let name = file_name(&path);
        // Before reading: a write in between makes the next save here refuse, rather than go unseen.
        let stamp = stamp(&path);
        let text = read_project(&path)?.ok_or_else(|| format!("{name} does not exist"))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("{name} is not a planck project: {e}"))?;
        let o = v.as_object().ok_or_else(|| format!("{name} is not a planck project"))?;
        if o.get("planck").and_then(Value::as_str) != Some(KIND) {
            return Err(format!("{name} is not a planck project (\"planck\": \"project\" is missing)"));
        }
        match o.get("version").and_then(Value::as_u64) {
            Some(VERSION) => {}
            Some(n) => return Err(format!("{name} is a project of version {n}, made by a newer planck; this one reads version {VERSION}")),
            None => return Err(format!("{name}: version (a whole number) is required")),
        }
        if let Some(k) = o.keys().find(|k| !["planck", "version", "savedBy", "files"].contains(&k.as_str())) {
            return Err(format!("{name}: unknown key {}", short(format!("{k:?}"))));
        }
        let list = o.get("files").and_then(Value::as_array).ok_or_else(|| format!("{name}: files (a list) is required"))?;
        if list.len() > MAX_FILES {
            return Err(format!("{name} lists {} files; a project holds at most {MAX_FILES}", list.len()));
        }
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        let mut files: Vec<Entry> = Vec::with_capacity(list.len());
        for (i, f) in list.iter().enumerate() {
            let at = |what: &str| format!("{name}: file {}: {what}", i + 1);
            let f = f.as_object().ok_or_else(|| at("an object with path and analysis is expected"))?;
            if let Some(k) = f.keys().find(|k| !["path", "analysis"].contains(&k.as_str())) {
                return Err(at(&format!("unknown key {}", short(format!("{k:?}")))));
            }
            let p =
                f.get("path").and_then(Value::as_str).filter(|p| !p.is_empty() && !p.contains('\0')).ok_or_else(|| at("path (text) is required"))?;
            let analysis = match f.get("analysis") {
                None | Some(Value::Null) => None,
                Some(a @ Value::Object(_)) => Some(a.clone()),
                Some(_) => return Err(at("analysis is a saved analysis (an object) or null")),
            };
            let p = key(&dir.join(p));
            if files.iter().any(|e| e.path == p) {
                return Err(at(&format!("{} is listed twice", short(file_name(&p)))));
            }
            files.push(Entry { path: p, analysis });
        }
        Ok(Project { path, files, stamp })
    }
}

/// `path` as a project in `dir` writes it: relative to `dir` with `/` where it can be, else as it is.
fn written(dir: &Path, path: &Path) -> String {
    // Read back from a folder reached through a link, `..` climbs from where the link points: a relative path that
    // then names another file is written absolute.
    // (Only a path that climbs: one below the folder stays in it.)
    let rel = relative(dir, path).filter(|r| {
        if !r.starts_with("..") {
            return true;
        }
        let back = dir.join(r);
        std::fs::metadata(path).is_err() || planck_thermogram::same_file(&back, path)
    });
    match rel {
        Some(r) => r.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/"),
        // `/` on Windows too (it reads them), so a project made there names its files alike.
        None if cfg!(windows) => path.to_string_lossy().replace('\\', "/"),
        None => path.to_string_lossy().into_owned(),
    }
}

/// `to` relative to the folder `from` (both absolute, as [`key`] gives them: a `..` left in stays), by their parts:
/// `None` when they share no more than their root (or not even that: two drives).
fn relative(from: &Path, to: &Path) -> Option<PathBuf> {
    // A `..` kept (it goes through a link) counts no level: written absolute, it reads back as the same path.
    if from.components().chain(to.components()).any(|c| c == Component::ParentDir) {
        return None;
    }
    let a: Vec<Component<'_>> = from.components().collect();
    let b: Vec<Component<'_>> = to.components().collect();
    let roots = |c: &[Component<'_>]| c.iter().take_while(|c| matches!(c, Component::Prefix(_) | Component::RootDir)).count();
    if roots(&a) != roots(&b) || a.iter().take(roots(&a)).ne(b.iter().take(roots(&b))) {
        return None;
    }
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    // Only the root in common (`/tmp/p` and `/home/…`): absolute reads better, and moves no better.
    if common <= roots(&a) && a.len() > roots(&a) {
        return None;
    }
    let mut out = PathBuf::new();
    for _ in common..a.len() {
        out.push("..");
    }
    for c in b.iter().skip(common) {
        out.push(c.as_os_str());
    }
    Some(out)
}

/// Why an analysis must not be written over the file at `path`: it is a planck project, or it is larger than any
/// sidecar (or can't be read), so planck can't tell. `None` when there is none, or it isn't a project.
pub(crate) fn not_for_an_analysis(path: &Path) -> Option<String> {
    match crate::peek(path, analysis::MAX_LEN) {
        crate::Peek::Missing | crate::Peek::NotFile => None,
        crate::Peek::TooLarge => Some(format!("it is over {} MiB, larger than any analysis", analysis::MAX_LEN >> 20)),
        crate::Peek::Unreadable(e) => Some(e),
        // Its marker read as a stream, not the whole text parsed.
        crate::Peek::Bytes(b) => (crate::marker(&b).as_deref() == Some(KIND)).then(|| "it is a planck project".to_owned()),
    }
}

/// The key a project knows a thermogram by: absolute, with `.` and `..` left out where that names the same file
/// (through a link, `link/..` may be elsewhere: then the path stays as given).
pub(crate) fn key(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let l = lexical(&abs);
    if l == abs || std::fs::metadata(&abs).is_err() || planck_thermogram::same_file(&l, &abs) { l } else { abs }
}

/// Where a project is read and written: [`key`], and a project reached through a link is the file linked to, so a
/// save writes where it was read from (not a new file in the link's place).
fn project_path(path: &Path) -> PathBuf {
    let path = key(path);
    match std::fs::symlink_metadata(&path) {
        Ok(m) if m.file_type().is_symlink() => std::fs::canonicalize(&path).unwrap_or(path),
        _ => path,
    }
}

/// `path` with `.` left out and each `..` taking off the part before it, by name alone.
pub(crate) fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            c => out.push(c.as_os_str()),
        }
    }
    out
}

/// A project's text: `None` when there is no file there; refused when it isn't a plain file or is over
/// [`MAX_LEN`].
fn read_project(path: &Path) -> Result<Option<String>, String> {
    match crate::peek(path, MAX_LEN) {
        crate::Peek::Missing => Ok(None),
        crate::Peek::NotFile => Err(format!("{} is not a file", file_name(path))),
        crate::Peek::TooLarge => Err(format!("{} is over {} MiB", file_name(path), MAX_LEN >> 20)),
        crate::Peek::Unreadable(e) => Err(e),
        crate::Peek::Bytes(b) => String::from_utf8(b).map(Some).map_err(|_| format!("{} is not text", file_name(path))),
    }
}

/// A file's sidecar as a project takes it in: the saved analysis object, or `None` when there is none or it isn't
/// one (it would be refused when the file opens; the project then holds the file as it is).
fn sidecar_value(file: &Path) -> Option<Value> {
    match crate::peek(&analysis::sidecar_path(file), analysis::MAX_LEN) {
        crate::Peek::Bytes(b) => serde_json::from_slice::<Value>(&b).ok().filter(Value::is_object),
        _ => None,
    }
}

/// Why `path` can't be a project's file: its name isn't text (UTF-8), or holds a NUL, which the project couldn't
/// name, or read back.
fn unnameable(path: &Path) -> Option<String> {
    match path.to_str() {
        Some(s) if !s.contains('\0') => None,
        _ => Some(format!("{} has a name a project can't hold (not UTF-8 text, or with a NUL)", short(file_name(path)))),
    }
}

/// Adds an analysis's size to `total`, refusing once the project would be over [`MAX_LEN`].
fn count(total: &mut u64, analysis: Option<&Value>) -> Result<(), String> {
    let n = analysis.map_or(0, |a| serde_json::to_vec(a).map_or(0, |v| v.len() as u64));
    *total = total.saturating_add(n);
    if *total >= MAX_LEN {
        return Err(format!("the project would be over {} MiB; nothing written", MAX_LEN >> 20));
    }
    Ok(())
}

impl Session {
    /// The open project's path, if one is open.
    pub fn project(&self) -> Option<&Path> {
        self.project.as_ref().map(|p| p.path.as_path())
    }

    /// Where a project may be written: a name ending in [`SUFFIX`], not the open thermogram's or a camera's
    /// thermogram, and over an existing file only when that is a planck project.
    fn refuse_for_project(&self, path: &Path) -> Result<(), String> {
        let name = file_name(path);
        if !name.to_ascii_lowercase().ends_with(SUFFIX) {
            return Err(format!("a project is saved as NAME{SUFFIX}, not {}", short(&name)));
        }
        if let Some(doc) = self.doc.as_ref()
            && planck_thermogram::same_file(path, &doc.path)
        {
            return Err("refusing to write the project over the open thermogram".to_owned());
        }
        match read_project(path) {
            Ok(None) => Ok(()),
            Ok(Some(text)) => match serde_json::from_str::<Value>(&text) {
                Ok(v) if v.get("planck").and_then(Value::as_str) == Some(KIND) => Ok(()),
                _ => Err(format!("refusing to write over {}: it is not a planck project", short(&name))),
            },
            Err(e) => Err(format!("refusing to write over {}: {e}", short(&name))),
        }
    }

    /// A new project at `path` with `files` (none given: the open file's folder, as listed), each with its sidecar
    /// (the open file with its analysis as it is now); saved at once, and open from then on.
    pub fn new_project(&mut self, path: &Path, files: Option<Vec<PathBuf>>, replace: bool) -> Result<String, String> {
        if matches!(self.files, crate::folder::Files::Memory(..)) {
            return Err("these files were given without a folder: a project needs one".to_owned());
        }
        let path = project_path(path);
        if self.project.as_ref().is_some_and(|p| p.path == path || planck_thermogram::same_file(&p.path, &path)) {
            return Err(format!("{} is the project open: Add files to the project… adds to it", file_name(&path)));
        }
        self.refuse_for_project(&path)?;
        if !replace && std::fs::symlink_metadata(&path).is_ok() {
            return Err(format!("{} is there; planck keeps it (project.new with replace writes over it)", file_name(&path)));
        }
        let files = match files {
            Some(f) => f.iter().map(|p| key(p)).collect::<Vec<_>>(),
            // The folder's thermograms: ordinary images with a thermogram's extension (a photo `.jpg`) left out.
            // The open file's folder (listed afresh while a project is open: the strip shows the project's files).
            None => {
                let open = self.doc.as_ref().map(|d| d.path.clone());
                let folder = match (&self.project, &open) {
                    (Some(_), Some(o)) => crate::folder::list_or_self(o),
                    _ => self.folder.clone(),
                };
                folder.iter().filter(|p| open.as_ref() == Some(*p) || self.files.probe(p)).map(|p| key(p)).collect()
            }
        };
        if files.len() > MAX_FILES {
            return Err(format!("a project holds at most {MAX_FILES} files"));
        }
        if let Some(why) = files.iter().find_map(|f| unnameable(f)) {
            return Err(why);
        }
        // The file shown stays shown, with its analysis in the project: nothing on screen is let go of.
        let open = self.doc.as_ref().map(|d| key(&d.path)).ok_or("no file is open")?;
        if !files.contains(&open) {
            return Err(format!("the project must hold the open file, {}", short(file_name(&open))));
        }
        // As a save writes it: only what reads back.
        let now = Some(self.analysis_text().and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string()))?);
        let mut entries: Vec<Entry> = Vec::with_capacity(files.len());
        let mut total = 0u64;
        for f in files {
            if entries.iter().any(|e| e.path == f) {
                continue;
            }
            // A file of the project open keeps the analysis saved in it.
            let analysis = match self.project.as_ref().and_then(|p| p.entry(&f)) {
                _ if f == open => now.clone(),
                Some(e) => e.analysis.clone(),
                None => sidecar_value(&f),
            };
            count(&mut total, analysis.as_ref())?;
            entries.push(Entry { path: f, analysis });
        }
        let mut project = Project { path, files: entries, stamp: None };
        project.write()?;
        let n = project.files.len();
        let name = file_name(&project.path);
        self.list(project.paths());
        self.project = Some(project);
        self.mark_saved();
        if let Some(doc) = self.doc.as_mut() {
            doc.sidecar = analysis::SidecarState::Applied;
            // As the project names it, so it is found among the files listed.
            doc.path = open;
        }
        // The open file's analysis is the new project's own now, whatever another project held for it.
        self.project_refused = None;
        Ok(format!("Saved the project {name} ({n} {})", if n == 1 { "file" } else { "files" }))
    }

    /// Lists `files` as the folder. A folder search or a file being read was asked for among the files as they
    /// were, and a paused search's place is in them: both are dropped.
    fn list(&mut self, files: Vec<PathBuf>) {
        let _ = self.stop_search();
        self.resume = None;
        self.folder = files;
        self.thumbs.set_files(&self.files, &self.folder);
    }

    /// Whether `path` is the open project (by name or as the same file).
    pub(crate) fn is_open_project(&self, path: &Path) -> bool {
        self.project.as_ref().is_some_and(|p| p.path == project_path(path) || planck_thermogram::same_file(&p.path, path))
    }

    /// Opens the project at `path`: its first thermogram that opens is shown, with its analysis.
    pub fn open_project(&mut self, path: &Path) -> Result<String, String> {
        let project = Project::read(path)?;
        if project.files.is_empty() {
            return Err(format!("{} lists no thermograms", file_name(&project.path)));
        }
        let previous = self.project.replace(project);
        match self.open_first() {
            Ok(msg) => Ok(msg),
            Err(e) => {
                self.project = previous;
                Err(e)
            }
        }
    }

    /// Takes the project at `path` as the open one without opening a file: the next file opened that it lists comes
    /// with its analysis (one it doesn't list closes it). The open file stays as it is.
    pub fn use_project(&mut self, path: &Path) -> Result<(), String> {
        let project = Project::read(path)?;
        // The same project read again keeps what it refused for the open file.
        if self.project.as_ref().is_none_or(|open| open.path != project.path) {
            self.project_refused = None;
        }
        self.project = Some(project);
        Ok(())
    }

    /// Opens the open project's first thermogram that opens, listing the project's files.
    fn open_first(&mut self) -> Result<String, String> {
        let project = self.project.as_ref().ok_or("no project is open")?;
        let (name, paths) = (file_name(&project.path), project.paths());
        let mut failed = Vec::new();
        for p in &paths {
            match self.open(p, false) {
                Ok(msg) => {
                    self.list(paths.clone());
                    let skipped = if failed.is_empty() { String::new() } else { format!(" ({} could not be opened)", failed.len()) };
                    return Ok(format!("Project {name}: {msg}{skipped}"));
                }
                Err(e) => failed.push(format!("{}: {e}", file_name(p))),
            }
        }
        Err(format!("none of {name}'s thermograms opens: {}", short(failed.join("; "))))
    }

    /// Adds `files` to the open project (each with its sidecar; one listed already is left as it is), and saves it.
    pub fn add_to_project(&mut self, files: Vec<PathBuf>) -> Result<String, String> {
        let mut project = self.project.clone().ok_or("no project is open")?;
        let mut added = 0usize;
        let mut total = 0u64;
        for e in &project.files {
            count(&mut total, e.analysis.as_ref())?;
        }
        for f in files {
            let f = key(&f);
            if let Some(why) = unnameable(&f) {
                return Err(why);
            }
            if project.entry(&f).is_some() {
                continue;
            }
            if project.files.len() >= MAX_FILES {
                return Err(format!("a project holds at most {MAX_FILES} files"));
            }
            let analysis = sidecar_value(&f);
            count(&mut total, analysis.as_ref())?;
            project.files.push(Entry { path: f, analysis });
            added += 1;
        }
        project.write()?;
        self.list(project.paths());
        let name = file_name(&project.path);
        self.project = Some(project);
        Ok(format!("Added {added} {} to {name}", if added == 1 { "file" } else { "files" }))
    }

    /// Takes `file` out of the open project (not the open file), and saves it. The file and its sidecar stay.
    pub fn remove_from_project(&mut self, file: &Path) -> Result<String, String> {
        let mut project = self.project.clone().ok_or("no project is open")?;
        let file = key(file);
        if self.doc.as_ref().is_some_and(|d| key(&d.path) == file) {
            return Err("this file is open: open another of the project's first".to_owned());
        }
        let before = project.files.len();
        project.files.retain(|e| e.path != file);
        if project.files.len() == before {
            return Err(format!("{} is not in the project", short(file_name(&file))));
        }
        project.write()?;
        self.list(project.paths());
        let name = file_name(&project.path);
        self.project = Some(project);
        Ok(format!("Took {} out of {name}", file_name(&file)))
    }

    /// Closes the open project: the open file stays, its folder is listed, and saving its analysis writes its
    /// sidecar again (one already there that wasn't read is kept unless replaced, as for a file opened without it).
    pub fn close_project(&mut self) -> Result<String, String> {
        let project = self.project.take().ok_or("no project is open")?;
        self.project_refused = None;
        if let Some(doc) = self.doc.as_mut() {
            doc.sidecar = analysis::SidecarState::None;
            let folder = crate::folder::list_or_self(&doc.path);
            self.list(folder);
        }
        Ok(format!("Closed the project {}", file_name(&project.path)))
    }

    /// The open file's analysis from the open project, as it opens: `None` when no project is open, or it doesn't
    /// list the file (the project is then closed: the file was opened from elsewhere).
    pub(crate) fn project_analysis(&mut self, file: &Path) -> Option<(String, Option<Value>)> {
        let project = self.project.as_ref()?;
        match project.entry(file) {
            Some(e) => Some((file_name(&project.path), e.analysis.clone())),
            None => {
                self.project = None;
                None
            }
        }
    }

    /// Saves the open file's analysis into the open project (and the project to its file): `None` when no project
    /// lists the open file.
    /// `replace`: also over an analysis the project holds for the file that couldn't be applied (another image's, a
    /// newer planck's), which is otherwise kept, as such a sidecar is.
    pub(crate) fn save_into_project(&mut self, replace: bool) -> Option<Result<String, String>> {
        let file = self.doc.as_ref()?.path.clone();
        let name = file_name(&self.project.as_ref()?.path);
        self.project.as_ref()?.entry(&file)?;
        if !replace && let Some((_, why)) = self.project_refused.as_ref().filter(|(p, _)| *p == file) {
            return Some(Err(format!(
                "the analysis {name} holds for {} was not applied ({why}); planck keeps it: Save analysis as… to {name}, or analysis.save with replace, writes over it",
                file_name(&file)
            )));
        }
        let v = match self.analysis_text().and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string())) {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        let mut project = self.project.clone()?;
        if let Some(e) = project.entry_mut(&file) {
            e.analysis = Some(v);
        }
        if let Err(e) = project.write() {
            return Some(Err(e));
        }
        let name = file_name(&project.path);
        self.project = Some(project);
        if let Some(doc) = self.doc.as_mut() {
            doc.sidecar = analysis::SidecarState::Applied;
        }
        self.project_refused = None;
        self.mark_saved();
        Some(Ok(format!("Saved the analysis to the project {name}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_written_relative_to_the_project_where_they_can_be() {
        // As paths: the separator is the platform's.
        let r = |a: &str, b: &str| relative(Path::new(a), Path::new(b));
        let p = |parts: &[&str]| Some(parts.iter().collect::<PathBuf>());
        assert_eq!(r("/a/b", "/a/b/c.jpg"), p(&["c.jpg"]));
        assert_eq!(r("/a/b", "/a/d/c.jpg"), p(&["..", "d", "c.jpg"]));
        assert_eq!(r("/a/b", "/a/x/y/c.jpg"), p(&["..", "x", "y", "c.jpg"]));
        assert_eq!(r("/a/b", "/x/c.jpg"), None, "only the root in common: absolute");
        assert_eq!(r("/a/l/../b", "/a/c.jpg"), None, "a `..` kept: absolute");
        assert_eq!(r("/a/b", "/a/link/../c.jpg"), None);
        assert_eq!(written(Path::new("/a/b"), Path::new("/x/c.jpg")), "/x/c.jpg");
        assert_eq!(lexical(Path::new("/a/./b/../c.jpg")), PathBuf::from("/a/c.jpg"));
        assert_eq!(written(Path::new("/a/b"), Path::new("/a/b/sub/c.jpg")), "sub/c.jpg");
    }
}
