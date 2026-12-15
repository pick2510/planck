//! Where an agent may read and write: two folders given when the server starts, nothing outside them.
//!
//! Every path a command takes is resolved before the command runs (relative to the folder concerned, links
//! followed, `..` gone) and must lie inside its folder; the command then gets the resolved path. What the session
//! reads by itself stays beside a file already admitted: the analysis saved next to it, and the other thermograms
//! of its folder when browsing.

use std::path::{Component, Path, PathBuf};

/// The two folders: thermograms and analyses are read from `read`, exports and saved analyses go to `write`.
#[derive(Debug, Clone)]
pub struct Access {
    read: PathBuf,
    write: PathBuf,
    /// The roots as given (made absolute, not resolved): a path spelled through them is taken from the root, so a
    /// root reached through a link (`~/thermo` → `/Volumes/Ext/thermo`) works in the spelling the user knows.
    read_given: PathBuf,
    write_given: PathBuf,
}

/// Which folder a path must lie in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Read,
    Write,
}

impl Access {
    /// Both folders, resolved; each must exist and be a folder.
    pub fn new(read: &Path, write: &Path) -> Result<Self, String> {
        let folder = |p: &Path, what: &str| -> Result<PathBuf, String> {
            let c = std::fs::canonicalize(p).map_err(|e| format!("{what} {}: {e}", p.display()))?;
            if !c.is_dir() {
                return Err(format!("{what} {} is not a folder", p.display()));
            }
            Ok(c)
        };
        let given = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_owned());
        Ok(Access { read: folder(read, "read root")?, write: folder(write, "write root")?, read_given: given(read), write_given: given(write) })
    }

    /// `alias` as another spelling of the folder for `kind`, if it is absolute and leads to that folder (through
    /// links): a path an agent spells through it is then taken from the folder, as one spelled through the folder
    /// as given is. It only names the folder: what may be read or written stays what the folder holds. Otherwise
    /// nothing changes.
    pub fn also_spelled(&mut self, kind: Kind, alias: &Path) {
        let (root, given) = match kind {
            Kind::Read => (&self.read, &mut self.read_given),
            Kind::Write => (&self.write, &mut self.write_given),
        };
        if alias.is_absolute() && std::fs::canonicalize(alias).is_ok_and(|c| c == *root) {
            *given = alias.to_owned();
        }
    }

    pub fn read_root(&self) -> &Path {
        &self.read
    }

    pub fn write_root(&self) -> &Path {
        &self.write
    }

    /// The refusal of a path missing or outside the folder for `kind`: one text for every such path of a kind.
    pub fn refusal(&self, path: &Path, kind: Kind) -> String {
        let root = match kind {
            Kind::Read => &self.read,
            Kind::Write => &self.write,
        };
        // One message for every path that doesn't resolve inside: why it doesn't (missing, outside, not readable)
        // is not told, as telling could say what exists outside. A file to write need not exist: its folder must.
        match kind {
            Kind::Read => {
                format!("{} is outside the folder this server may read, or not there, or not readable ({})", path.display(), root.display())
            }
            Kind::Write => format!(
                "{}: its folder is outside the folder this server may write, or not there, or can't be reached ({})",
                path.display(),
                root.display()
            ),
        }
    }

    /// `path` resolved, if it lies in the folder for `kind`. A relative path is taken from that folder. A path to
    /// write need not exist yet, but its folder must.
    ///
    /// For writing, the name written is checked, not what it may point to: its folder resolved, then its own name,
    /// which must be a plain name (no trailing `/`, `.` or `..`, nothing that reads otherwise on its own; on Windows,
    /// for reads too, no `:`) and must not be a link (to a file in the root or
    /// anywhere else, or to nothing). The exports write the file in place; `analysis.save` writes a temporary file
    /// and renames it over the name. A file hard-linked from elsewhere is the same file either way, which only
    /// someone else with access to the folder can arrange (see below).
    ///
    /// The check is of names at the time of the call: someone else able to change the folders meanwhile (swap a
    /// folder for a link) can still redirect the read or write that follows. It confines the agent, not other users
    /// of the machine.
    pub fn check(&self, path: &Path, kind: Kind) -> Result<PathBuf, String> {
        let (root, given) = match kind {
            Kind::Read => (&self.read, &self.read_given),
            Kind::Write => (&self.write, &self.write_given),
        };
        // Missing, outside and unresolvable are refused alike, before anything else is said about the path: the
        // reply tells nothing about what exists outside the root.
        let refuse = || self.refusal(path, kind);
        let folder_named = || format!("{} is a folder, not a file", path.display());
        // The path as given must end in a plain name: `components` drops a trailing `/` or `/.`, which name a folder
        // (and would have the checks below look at the wrong thing), so the text's last segment is looked at too.
        // (On Windows `C:out.csv` has no separator; it is refused below, as is `\out.csv` (rooted, no drive):
        // neither is relative to the root nor absolute.)
        let text = path.as_os_str().to_string_lossy();
        if matches!(text.rsplit(std::path::is_separator).next().unwrap_or_default(), "" | "." | "..") {
            return Err(folder_named());
        }
        // The path is taken apart by itself, not joined to the root first: on Windows the root is a verbatim path
        // (`\\?\C:\…`), in which `/` doesn't separate.
        let name = match path.components().next_back() {
            Some(Component::Normal(n)) => n.to_owned(),
            _ => return Err(folder_named()),
        };
        // The name must stay one plain name on its own (a guard behind the `:` rule on Windows): on Windows `sub\C:x.csv` ends in `C:x.csv`, which joined to
        // a folder replaces it (relative to drive C). Refused alike, whatever is there.
        // On Windows a `:` in a name always means a drive or a data stream (`link.csv:s`, which the link check would
        // miss: the stream is opened through the link): refused too.
        let colon = cfg!(windows) && name.to_string_lossy().contains(':');
        if colon || !matches!(Path::new(&name).components().collect::<Vec<_>>()[..], [Component::Normal(n)] if n == name) {
            return Err(refuse());
        }
        // Its folder, walked as the system walks it (see `walk`), must lie inside the root. A path in the root's
        // given spelling is walked from the root.
        let parent = path.parent().unwrap_or(Path::new(""));
        let parent = if path.is_absolute() { parent.strip_prefix(given).unwrap_or(parent) } else { parent };
        let folder = walk(parent, root).filter(|f| f.starts_with(root)).ok_or_else(refuse)?;
        let entry = folder.join(&name);
        // And the file joined lies in the folder checked.
        if entry.parent() != Some(folder.as_path()) {
            return Err(refuse());
        }
        let resolved = match kind {
            // A read follows a link at the end too: where it leads must be inside.
            Kind::Read => std::fs::canonicalize(&entry).ok().filter(|p| p.starts_with(root)).ok_or_else(refuse)?,
            // A write replaces the name itself: it must not be a link.
            Kind::Write => {
                if std::fs::symlink_metadata(&entry).is_ok_and(|m| m.file_type().is_symlink()) {
                    return Err(format!("{} is a link; give the file it points to, or another name", path.display()));
                }
                // Nor anything but a file: writing to a FIFO waits for a reader, and would hang the server.
                if std::fs::symlink_metadata(&entry).is_ok_and(|m| !m.is_file() && !m.is_dir()) {
                    return Err(format!("{} is not a plain file; give another name", path.display()));
                }
                entry
            }
        };
        if resolved.is_dir() { Err(folder_named()) } else { Ok(resolved) }
    }
}

/// `path` walked one part at a time as the system walks it (a link followed where it stands, then `..` from where it
/// led), never stepping anywhere but inside `root` or on the way to it (a folder `root` lies in). So nothing outside
/// is walked into, and `../x/../in`, or a link out followed by `..`, can't tell whether `x` exists: such a path is
/// refused (`None`) whatever is there. The one thing it can tell is that a name beside the way to the root is a link
/// leading back towards it (`/var` for `/private/var`), which such a path needs to work.
///
/// A relative `path` starts at `root`; an absolute one at its own start (drive and root), resolved so that it is
/// spelled as `root` is (the verbatim `\\?\C:\` on Windows). A path already resolved (as a folder's files are,
/// when browsing) is taken as it is, at the cost of one lookup (which may look at it outside the root: the reply is
/// the same refusal either way).
fn walk(path: &Path, root: &Path) -> Option<PathBuf> {
    let near = |p: &Path| p.starts_with(root) || root.starts_with(p);
    if path.is_absolute() && std::fs::canonicalize(path).is_ok_and(|c| c == path) {
        return near(path).then(|| path.to_owned());
    }
    // `C:x` on Windows: relative to that drive's current folder, neither the root nor absolute: refused.
    if !path.is_absolute() && path.components().next().is_some_and(|c| matches!(c, Component::Prefix(_) | Component::RootDir)) {
        return None;
    }
    let start: PathBuf = path.components().take_while(|c| matches!(c, Component::Prefix(_) | Component::RootDir)).collect();
    let mut at = if start.as_os_str().is_empty() { root.to_owned() } else { std::fs::canonicalize(&start).ok()? };
    for c in path.components() {
        match c {
            Component::Prefix(_) | Component::RootDir | Component::CurDir => {}
            // At the filesystem's root `..` stays there, as `pop` does.
            // `..` only out of a folder, as the system has it (`t.png/..` fails there).
            Component::ParentDir => {
                if !at.is_dir() {
                    return None;
                }
                at.pop();
                if !near(&at) {
                    return None;
                }
            }
            Component::Normal(n) => {
                at.push(n);
                let link = std::fs::symlink_metadata(&at).ok()?.file_type().is_symlink();
                if link {
                    // Followed whole (links within links, loops refused by the system).
                    at = std::fs::canonicalize(&at).ok()?;
                }
                if !near(&at) {
                    return None;
                }
            }
        }
    }
    Some(at)
}

/// What a command does with files, for [`Access`]: `None` for a command that touches none.
pub fn files(id: &str) -> Option<Files> {
    match id {
        "file.open" | "compare.open" | "analysis.apply" | "measure.compare" | "mask.importEmissivity" | "report.loadTemplate" | "climate.loadLog" => {
            Some(Files::Read)
        }
        "export.render"
        | "export.temperatures"
        | "export.uncertainty"
        | "export.surfaceHumidity"
        | "export.frsi"
        | "export.difference"
        | "export.measurements"
        | "measure.saveProfile"
        | "export.report"
        | "report.saveTemplate" => Some(Files::Write),
        "analysis.save" => Some(Files::SaveAnalysis),
        "stitch.run" => Some(Files::Stitch),
        // A project names the files it lists and reads and writes them later, beyond what the roots check here.
        "project.new" | "project.open" | "project.add" | "project.remove" | "project.close" => Some(Files::NotOffered),
        _ => None,
    }
}

/// See [`files`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Files {
    /// Reads the file at its `path`.
    Read,
    /// Writes the file at its `path`.
    Write,
    /// Writes at its `path`, or without one beside the open thermogram.
    SaveAnalysis,
    /// Reads the files at its `paths` and writes the one at its `path`.
    Stitch,
    /// Not offered over MCP: refused whatever its parameters.
    NotOffered,
}

/// The parameters that name files: a command taking one must be listed in [`files`].
pub const FILE_KEYS: [&str; 3] = ["path", "paths", "files"];
