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
        Ok(Access { read: folder(read, "read root")?, write: folder(write, "write root")? })
    }

    pub fn read_root(&self) -> &Path {
        &self.read
    }

    pub fn write_root(&self) -> &Path {
        &self.write
    }

    /// `path` resolved, if it lies in the folder for `kind`. A relative path is taken from that folder. A path to
    /// write need not exist yet, but its folder must.
    ///
    /// A write replaces the directory entry it names (the engine writes a temporary file and renames it there), so
    /// for writing it is that entry that is checked, not what it may point to: its folder resolved, then its own
    /// name, which must not be a link (to a file in the root or anywhere else, or to nothing).
    ///
    /// The check is of names at the time of the call: someone else able to change the folders meanwhile (swap a
    /// folder for a link) can still redirect the read or write that follows. It confines the agent, not other users
    /// of the machine.
    pub fn check(&self, path: &Path, kind: Kind) -> Result<PathBuf, String> {
        let root = match kind {
            Kind::Read => &self.read,
            Kind::Write => &self.write,
        };
        let joined = root.join(path);
        let resolved = match kind {
            Kind::Read => std::fs::canonicalize(&joined).map_err(|e| format!("{}: {e}", path.display()))?,
            Kind::Write => {
                if std::fs::symlink_metadata(&joined).is_ok_and(|m| m.file_type().is_symlink()) {
                    return Err(format!("{} is a link; give the file it points to, or another name", path.display()));
                }
                // Its own name: a plain name, not `..` or a root.
                let name = match joined.components().next_back() {
                    Some(Component::Normal(n)) => n.to_owned(),
                    // `.`, `..` or a root: a folder.
                    _ => return Err(format!("{} is a folder, not a file", path.display())),
                };
                let parent = joined.parent().ok_or_else(|| format!("{} has no folder", path.display()))?;
                std::fs::canonicalize(parent).map_err(|e| format!("{}: {e}", parent.display()))?.join(name)
            }
        };
        if resolved.is_dir() {
            Err(format!("{} is a folder, not a file", path.display()))
        } else if resolved.starts_with(root) {
            Ok(resolved)
        } else {
            let what = match kind {
                Kind::Read => "read",
                Kind::Write => "write",
            };
            Err(format!("{} is outside the folder this server may {what} ({})", path.display(), root.display()))
        }
    }
}

/// What a command does with files, for [`Access`]: `None` for a command that touches none.
pub fn files(id: &str) -> Option<Files> {
    match id {
        "file.open" | "analysis.apply" | "measure.compare" => Some(Files::Read),
        "export.render" | "export.temperatures" | "export.uncertainty" | "export.measurements" | "measure.saveProfile" => Some(Files::Write),
        "analysis.save" => Some(Files::SaveAnalysis),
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
}
