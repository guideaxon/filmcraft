//! Confines the file paths an MCP automation client may read or write (AGENTS.md rule 18: agent
//! entry points must refuse to start without `--automation-read-root` / `--automation-write-root`
//! and must refuse file access outside them).
//!
//! [`PathPolicy`] is checked once, centrally, in [`crate::server::FilmcraftMcp::run`]: every tool
//! (`command_run`, `command_batch`, `media_import`, …) ends up there, so a client cannot reach an
//! engine command that touches the filesystem without going through this check first.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::AutomationError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    /// An existing file or directory the command reads (imports, opens, lists, probes).
    Read,
    /// A file the command creates or overwrites (saves, exports).
    Write,
}

/// `(command id, param key)` pairs whose path (a single string, or an array of strings) is read.
const READ_PATHS: &[(&str, &str)] = &[
    ("file.import", "paths"),
    ("file.open", "path"),
    ("file.importAaf", "path"),
    ("file.importImageSequence", "path"),
    ("file.importFromMediaBrowser", "paths"),
    ("file.mediaPropertiesFile", "path"),
    ("captions.import", "path"),
    ("lut.import", "path"),
    ("lumetri.setInputLut", "path"),
    ("lumetri.setLook", "path"),
    ("lumetri.presets", "folder"),
    ("lumetri.presetThumbnails", "folder"),
    ("export.presets.import", "path"),
    ("presets.import", "path"),
    ("shortcuts.import", "path"),
    ("labels.importPreset", "path"),
    ("mediaBrowser.list", "path"),
    ("mediaBrowser.navigate", "path"),
    ("mediaBrowser.select", "paths"),
    ("mediaBrowser.favorite", "path"),
    ("mediaBrowser.import", "paths"),
    ("mediaBrowser.openInSource", "path"),
    ("mediaBrowser.probe", "path"),
    ("media.attachProxies", "path"),
    ("media.attachProxies", "paths"),
    ("media.reconnectFullRes", "path"),
    ("media.relink", "path"),
    ("media.replaceFootage", "path"),
    ("graphics.newFromFile", "path"),
    ("graphics.template.install", "path"),
    ("edit.pasteMedia", "paths"),
];

/// `(command id, param key)` pairs whose path is written.
const WRITE_PATHS: &[(&str, &str)] = &[
    ("file.save", "path"),
    ("file.saveAs", "path"),
    ("file.saveCopy", "path"),
    ("file.saveAsTemplate", "path"),
    ("file.exportEdl", "path"),
    ("file.exportFcpxml", "path"),
    ("file.exportFcp7Xml", "path"),
    ("file.exportOtio", "path"),
    ("file.exportMedia", "path"),
    ("file.exportAle", "path"),
    ("file.exportFrame", "path"),
    ("file.exportSelectionProject", "path"),
    ("file.exportGraphicsTemplate", "path"),
    // control-channel method (`ui_control`), not an engine command
    ("ui.screenshot", "path"),
    ("graphics.template.export", "path"),
    ("graphics.template.thumbnail", "path"),
    ("captions.export", "path"),
    ("lut.export", "path"),
    ("lumetri.exportCube", "path"),
    ("lumetri.presetThumbnails", "path"),
    ("export.presets.export", "path"),
    ("export.quick", "path"),
    ("export.resolve", "path"),
    ("export.queue.add", "path"),
    ("presets.export", "path"),
    ("shortcuts.export", "path"),
    ("labels.exportPreset", "path"),
    ("media.createProxies", "destination"),
];

/// Param keys (anywhere a command id isn't recognized above) whose string value names a path, so
/// an unlisted or future command still gets *some* confinement instead of none.
const FALLBACK_PATH_KEYS: &[&str] = &["path", "paths", "destination", "folder", "dir"];

/// Commands that write generated files into `dir`, and into a folder of their own choosing (next to
/// the project or the source media) when it is omitted. That default is outside the write roots,
/// so a confined server requires an explicit `dir`, which the fallback check then confines.
const REQUIRES_DIR: &[&str] = &["clip.extractAudio", "audio.voiceover.stop", "tts.create", "tts.edit"];

/// Roots an automation client may read from and write to, canonicalized once at startup.
#[derive(Clone, Default)]
pub struct PathPolicy {
    read_roots: Vec<PathBuf>,
    write_roots: Vec<PathBuf>,
}

impl PathPolicy {
    /// Canonicalizes every root up front, so a later check is a cheap prefix comparison and a
    /// root typo (or one that doesn't exist) is reported now, not on the first file access.
    pub fn new(read_roots: Vec<PathBuf>, write_roots: Vec<PathBuf>) -> Result<Self, AutomationError> {
        let canon = |roots: Vec<PathBuf>, flag: &str| -> Result<Vec<PathBuf>, AutomationError> {
            roots.into_iter().map(|r| std::fs::canonicalize(&r).map_err(|e| AutomationError::BadRequest(format!("{flag} {}: {e}", r.display())))).collect()
        };
        Ok(Self { read_roots: canon(read_roots, "--automation-read-root")?, write_roots: canon(write_roots, "--automation-write-root")? })
    }

    /// The canonical roots this policy allows: `(read, write)`.
    pub fn roots(&self) -> (&[PathBuf], &[PathBuf]) {
        (&self.read_roots, &self.write_roots)
    }

    /// Checks every path parameter `id`'s command is known to take, failing closed: a path
    /// outside the allowed roots, or one that can't be resolved at all, is rejected.
    pub fn check(&self, id: &str, params: &Value) -> Result<(), AutomationError> {
        if REQUIRES_DIR.contains(&id) && params.get("dir").is_none_or(Value::is_null) {
            return Err(AutomationError::BadRequest(format!(
                "{id}: pass `dir` (a folder inside an --automation-write-root); without it the engine would write outside the allowed roots"
            )));
        }
        let mut covered: Vec<&str> = Vec::new();
        for &(cmd, key) in READ_PATHS {
            if cmd == id {
                covered.push(key);
                self.check_param(id, params, key, Access::Read)?;
            }
        }
        for &(cmd, key) in WRITE_PATHS {
            if cmd == id {
                covered.push(key);
                self.check_param(id, params, key, Access::Write)?;
            }
        }
        // Any other parameter that looks like a path (an unlisted command, or an unlisted key of a
        // listed one) is still confined. We can't tell whether it is read or written, so it must
        // be inside a write root (the stricter side, and a write root is also readable): an
        // unlisted command can never write into a read-only root. Add the command to the tables
        // above to let it read from a read root.
        for key in FALLBACK_PATH_KEYS {
            if !covered.contains(key) {
                self.check_param(id, params, key, Access::Write)?;
            }
        }
        Ok(())
    }

    /// Checks a control-channel call (`ui_control`): `engine.execute` runs any engine command, so
    /// its inner command and params are checked like a direct command; other methods (for example
    /// `ui.screenshot {path}`) are checked by their own parameters.
    pub fn check_control(&self, method: &str, params: &Value) -> Result<(), AutomationError> {
        if method == "engine.execute" {
            let Some(command) = params.get("command").and_then(Value::as_str) else {
                return Err(AutomationError::BadRequest("engine.execute: `command` must be a string".into()));
            };
            return self.check(command, params.get("params").unwrap_or(&Value::Null));
        }
        self.check(method, params)
    }

    fn check_param(&self, id: &str, params: &Value, key: &str, access: Access) -> Result<(), AutomationError> {
        let Some(value) = params.get(key) else { return Ok(()) };
        match value {
            Value::String(s) => self.check_path(id, s, access),
            Value::Array(items) => {
                for item in items {
                    let Some(s) = item.as_str() else {
                        return Err(AutomationError::BadRequest(format!("{id}: `{key}` must be an array of strings")));
                    };
                    self.check_path(id, s, access)?;
                }
                Ok(())
            }
            Value::Null => Ok(()),
            // fail closed: a path parameter of any other shape could not be checked
            _ => Err(AutomationError::BadRequest(format!("{id}: `{key}` must be a string or an array of strings"))),
        }
    }

    fn check_path(&self, id: &str, path: &str, access: Access) -> Result<(), AutomationError> {
        let roots: Vec<&PathBuf> = match access {
            // a write root is also readable: a client that just wrote a file there may read it back
            Access::Read => self.read_roots.iter().chain(self.write_roots.iter()).collect(),
            Access::Write => self.write_roots.iter().collect(),
        };
        let resolved = resolve(Path::new(path)).map_err(|_| {
            AutomationError::BadRequest(format!("{id}: not allowed to use `{path}` (must be an absolute path without `..` inside the automation roots)"))
        })?;
        if roots.iter().any(|r| resolved.starts_with(r)) {
            Ok(())
        } else {
            let kind = match access {
                Access::Read => "read",
                Access::Write => "write",
            };
            Err(AutomationError::BadRequest(format!("{id}: not allowed to {kind} `{path}` (outside the automation roots)")))
        }
    }
}

/// Canonicalizes `path`, resolving symlinks; for a path that doesn't exist yet (a new export, a
/// project about to be saved) walks up to the nearest existing ancestor, canonicalizes that, and
/// re-appends the remainder, so the check still goes through the real filesystem rather than
/// trusting the client's literal (possibly symlinked) string.
///
/// Relative paths are refused: the engine may run in another process (bridge mode) with a
/// different working directory, so "relative to here" would not be what the engine opens. `..` is
/// refused too: it cannot be resolved against components that don't exist yet, and Windows folds
/// it away lexically, so the remainder would be re-appended wrongly and escape the root.
fn resolve(path: &Path) -> std::io::Result<PathBuf> {
    use std::io::{Error, ErrorKind};
    if !path.is_absolute() {
        return Err(Error::new(ErrorKind::InvalidInput, "path is not absolute"));
    }
    if path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(Error::new(ErrorKind::InvalidInput, "path contains `..`"));
    }
    if let Ok(p) = std::fs::canonicalize(path) {
        return Ok(p);
    }
    let mut remainder: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = path;
    loop {
        if let Some(name) = cur.file_name() {
            remainder.push(name.to_owned());
        }
        match cur.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => {
                if let Ok(base) = std::fs::canonicalize(parent) {
                    remainder.reverse();
                    let mut full = base;
                    for part in remainder {
                        full.push(part);
                    }
                    return Ok(full);
                }
                cur = parent;
            }
            _ => return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no accessible ancestor directory")),
        }
    }
}

#[cfg(test)]
mod tests;
