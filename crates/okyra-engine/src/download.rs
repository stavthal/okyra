//! Where `download` keeps files. Cuts model turns and manual clicks: a
//! button that downloads an invoice becomes one action that returns a path.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::{Error, Result};

/// `~/Downloads`, where a person would look for the file.
pub fn default_folder() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .map(|home| Path::new(&home).join("Downloads"))
        .ok_or_else(|| Error::Download("HOME is not set; pass a folder with to".into()))
}

/// A folder only this daemon writes to, where okyra's own browser saves a
/// download under its guid before it gets its real name.
pub fn staging_folder() -> Result<PathBuf> {
    let dir = std::env::temp_dir()
        .join("okyra-downloads")
        .join(std::process::id().to_string());
    std::fs::create_dir_all(&dir).map_err(|e| io_error(&dir, e))?;
    Ok(dir)
}

/// Every frame id in a Page.getFrameTree tree, so a download can be tied to
/// this tab.
pub fn frame_ids(tree: &Value) -> Vec<String> {
    let mut ids: Vec<String> = tree["frame"]["id"]
        .as_str()
        .map(str::to_owned)
        .into_iter()
        .collect();
    for child in tree["childFrames"].as_array().into_iter().flatten() {
        ids.extend(frame_ids(child));
    }
    ids
}

/// True when a Browser.downloadWillBegin came from one of `frames`. The
/// okyra extension cannot name the frame, so an event without one counts.
pub fn ours(params: &Value, frames: &[String]) -> bool {
    match params["frameId"].as_str() {
        Some(id) => frames.iter().any(|f| f == id),
        None => true,
    }
}

/// The site's file name with no folder parts, so it cannot write elsewhere.
pub fn safe_name(suggested: &str) -> String {
    let name = suggested
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim()
        .trim_start_matches('.');
    if name.is_empty() {
        "download".to_owned()
    } else {
        name.to_owned()
    }
}

/// Where someone's own browser saved a finished download: the path the
/// browser reports, else their Downloads folder under the site's name.
pub fn finished_path(done: &Value, name: &str) -> Result<PathBuf> {
    if let Some(path) = done["filePath"].as_str().filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    let guess = default_folder()?.join(name);
    if guess.exists() {
        Ok(guess)
    } else {
        Err(Error::Download(format!(
            "the download finished but the browser did not say where; look for {name} in its download folder"
        )))
    }
}

/// Moves `saved` into `dest` as `name`, adding " (2)", " (3)" rather than
/// overwriting a file already there. A file already in `dest` stays put.
pub fn keep(saved: &Path, dest: &Path, name: &str) -> Result<PathBuf> {
    std::fs::create_dir_all(dest).map_err(|e| io_error(dest, e))?;
    if saved.parent() == Some(dest) && saved.file_name().is_some_and(|n| n == name) {
        return Ok(saved.to_path_buf());
    }
    let target = free_name(dest, name);
    if std::fs::rename(saved, &target).is_err() {
        // Another disk: copy, then remove the original.
        std::fs::copy(saved, &target).map_err(|e| io_error(&target, e))?;
        let _ = std::fs::remove_file(saved);
    }
    Ok(target)
}

fn free_name(dest: &Path, name: &str) -> PathBuf {
    let first = dest.join(name);
    if !first.exists() {
        return first;
    }
    let path = Path::new(name);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| dest.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .expect("some free name")
}

fn io_error(path: &Path, e: std::io::Error) -> Error {
    Error::Io(std::io::Error::new(
        e.kind(),
        format!("{}: {e}", path.display()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_lose_folder_parts() {
        assert_eq!(safe_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_name("invoice 7.pdf"), "invoice 7.pdf");
        assert_eq!(safe_name(".hidden"), "hidden");
        assert_eq!(safe_name(""), "download");
    }

    #[test]
    fn frames_and_ownership() {
        let tree = json!({ "frame": { "id": "A" }, "childFrames": [{ "frame": { "id": "B" } }] });
        let ids = frame_ids(&tree);
        assert_eq!(ids, ["A", "B"]);
        assert!(ours(&json!({ "frameId": "B" }), &ids));
        assert!(!ours(&json!({ "frameId": "Z" }), &ids));
        assert!(ours(&json!({}), &ids));
    }

    #[test]
    fn keep_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("okyra-keep-{}", std::process::id()));
        let dest = dir.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(dest.join("a.pdf"), "old").unwrap();
        let saved = dir.join("guid-1");
        std::fs::write(&saved, "new").unwrap();
        let kept = keep(&saved, &dest, "a.pdf").unwrap();
        assert_eq!(kept, dest.join("a (2).pdf"));
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "new");
        assert!(!saved.exists());
        assert_eq!(keep(&kept, &dest, "a (2).pdf").unwrap(), kept);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
