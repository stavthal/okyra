//! Where `upload` gets its files and how it carries them into a page that
//! has no file input. Cuts model turns: a drop zone, a pasted image or a
//! file on the web is one `upload` instead of a script or a manual download.
//! `paste` sends html and text through the same drop and paste builder.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use serde_json::{Value, json};

use crate::{Error, Result, is_url};

/// Files a drop or a paste carries inside one CDP message, so their total
/// stays well under what the browser and the extension relay accept.
const INLINE_LIMIT: u64 = 25 * 1024 * 1024;

/// Downloads older than this are deleted on the next download. A file input
/// reads its file only when the form sends it, so they cannot go at once.
const DOWNLOAD_KEEP: Duration = Duration::from_secs(24 * 60 * 60);

const DOWNLOAD_TIMEOUT_SECS: &str = "120";
const DOWNLOAD_MAX_BYTES: &str = "104857600";

/// Called as (find, target, items, kind). Builds the items in the page and
/// fires a drop (dragenter, dragover, drop) or a paste on the target, the
/// events a person dragging or pasting would cause. An item is a file
/// (name, type, base64 data) or a string of one type (type, text). A paste
/// goes to the focused element when it is inside the target, as a real one
/// would. Returns whether the page took them (a handler called
/// preventDefault), or null when the target is missing.
pub const DELIVER_JS: &str = r#"(find, target, items, kind) => {
  const el = find(target);
  if (!el || !el.isConnected) return null;
  el.scrollIntoView({ block: "center", inline: "center" });
  const data = new DataTransfer();
  for (const f of items) {
    if (typeof f.text === "string") {
      data.setData(f.type, f.text);
      continue;
    }
    const bytes = Uint8Array.from(atob(f.data), (c) => c.charCodeAt(0));
    data.items.add(new File([bytes], f.name, { type: f.type, lastModified: Date.now() }));
  }
  const init = { bubbles: true, cancelable: true, composed: true };
  if (kind === "paste") {
    if (!el.contains(document.activeElement) && el.focus) el.focus();
    const at = el.contains(document.activeElement) ? document.activeElement : el;
    return { handled: !at.dispatchEvent(new ClipboardEvent("paste", { ...init, clipboardData: data })) };
  }
  const r = el.getBoundingClientRect();
  const at = { ...init, dataTransfer: data, clientX: r.x + r.width / 2, clientY: r.y + r.height / 2 };
  el.dispatchEvent(new DragEvent("dragenter", at));
  const over = !el.dispatchEvent(new DragEvent("dragover", at));
  const dropped = !el.dispatchEvent(new DragEvent("drop", at));
  return { handled: over || dropped };
}"#;

/// Called as (deliver, find, target, html, text) on a focused target.
/// Pastes the html (text/html) and the text (text/plain), the text made
/// from the html when null: cells split by tabs, rows and blocks by lines.
/// A page that ignores the paste gets the html inserted by the editor's own
/// command when the field is rich text: `insert_html`. Otherwise it answers
/// `insert_text` with the text for the caller to type in.
pub const PASTE_JS: &str = r#"(deliver, find, target, html, text) => {
  let plain = text;
  if (plain === null) {
    const doc = new DOMParser().parseFromString(html, "text/html");
    const walk = doc.createTreeWalker(doc.body, NodeFilter.SHOW_TEXT);
    const blank = [];
    while (walk.nextNode()) if (!walk.currentNode.data.trim()) blank.push(walk.currentNode);
    for (const node of blank) node.remove();
    for (const cell of doc.querySelectorAll("td, th")) if (cell.nextElementSibling) cell.append("\t");
    for (const block of doc.querySelectorAll("tr, p, div, li, br, h1, h2, h3, h4, h5, h6")) block.append("\n");
    plain = doc.body.textContent.replace(/\n+/g, "\n").trim();
  }
  const items = [{ type: "text/plain", text: plain }];
  if (html !== null) items.unshift({ type: "text/html", text: html });
  const pasted = deliver(find, target, items, "paste");
  if (!pasted) return null;
  if (pasted.handled) return { via: "paste" };
  const at = document.activeElement;
  if (html !== null && at?.isContentEditable && document.execCommand("insertHTML", false, html)) {
    return { via: "insert_html" };
  }
  return { via: "insert_text", text: plain };
}"#;

/// Absolute paths for every file, URLs downloaded first. Blocking: run it
/// off the async threads.
pub fn resolve(files: &[PathBuf]) -> Result<Vec<PathBuf>> {
    files
        .iter()
        .map(|file| {
            let local = if is_url(file) {
                download(&file.to_string_lossy())?
            } else {
                file.clone()
            };
            std::fs::canonicalize(&local).map_err(|e| io_error(&local, e))
        })
        .collect()
}

/// The files as page data for DELIVER_JS: name, MIME type and base64 bytes.
pub fn inline(files: &[PathBuf]) -> Result<Value> {
    let mut total = 0;
    let mut out = Vec::with_capacity(files.len());
    for file in files {
        let bytes = std::fs::read(file).map_err(|e| io_error(file, e))?;
        total += bytes.len() as u64;
        if total > INLINE_LIMIT {
            return Err(Error::Upload(format!(
                "a drop or paste carries at most {} MB; use a file input for bigger files",
                INLINE_LIMIT / 1024 / 1024
            )));
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        out.push(json!({
            "name": name,
            "type": mime(file),
            "data": base64::engine::general_purpose::STANDARD.encode(bytes),
        }));
    }
    Ok(Value::Array(out))
}

/// Downloads `url` with curl into a folder of its own, named as the server
/// names it (Content-Disposition) or after the URL. Public files only: it
/// sends none of the browser's cookies.
fn download(url: &str) -> Result<PathBuf> {
    let root = std::env::temp_dir().join("okyra-uploads");
    remove_old(&root);
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = root.join(format!("{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| io_error(&dir, e))?;
    let output = Command::new("curl")
        .args(["--fail", "--silent", "--show-error", "--location"])
        .args(["--max-time", DOWNLOAD_TIMEOUT_SECS])
        .args(["--max-filesize", DOWNLOAD_MAX_BYTES])
        .args(["--remote-name", "--remote-header-name", "--output-dir"])
        .arg(&dir)
        .arg(url)
        .output()
        .map_err(|e| Error::Upload(format!("could not run curl to download {url}: {e}")))?;
    if !output.status.success() {
        let _ = std::fs::remove_dir_all(&dir);
        let reason = String::from_utf8_lossy(&output.stderr);
        return Err(Error::Upload(format!(
            "download of {url} failed: {}",
            reason.trim()
        )));
    }
    let mut saved = std::fs::read_dir(&dir)
        .map_err(|e| io_error(&dir, e))?
        .filter_map(|entry| entry.ok().map(|e| e.path()));
    saved
        .next()
        .ok_or_else(|| Error::Upload(format!("download of {url} saved no file")))
}

fn remove_old(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > DOWNLOAD_KEEP);
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// The MIME type a browser would give the file, from its extension, so
/// drop zones that filter by type (images only, PDF only) accept it.
fn mime(file: &Path) -> &'static str {
    let ext = file
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "svg" => "image/svg+xml",
        "txt" | "md" => "text/plain",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "json" => "application/json",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

fn io_error(file: &Path, e: std::io::Error) -> Error {
    Error::Io(std::io::Error::new(
        e.kind(),
        format!("{}: {e}", file.display()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mime_follows_the_extension() {
        assert_eq!(mime(Path::new("/a/CV.PDF")), "application/pdf");
        assert_eq!(mime(Path::new("/a/shot.png")), "image/png");
        assert_eq!(mime(Path::new("/a/noext")), "application/octet-stream");
    }

    #[test]
    fn inline_refuses_more_than_the_limit() {
        let dir = std::env::temp_dir().join(format!("okyra-inline-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("big.bin");
        std::fs::File::create(&big)
            .unwrap()
            .set_len(INLINE_LIMIT + 1)
            .unwrap();
        assert!(matches!(inline(&[big]), Err(Error::Upload(_))));
        let small = dir.join("note.txt");
        std::fs::write(&small, "hi").unwrap();
        let data = inline(&[small]).unwrap();
        assert_eq!(data[0]["name"], "note.txt");
        assert_eq!(data[0]["type"], "text/plain");
        assert_eq!(data[0]["data"], "aGk=");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
