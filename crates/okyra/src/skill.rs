//! The agent skill (`skills/okyra/SKILL.md`), built into the binary so
//! `okyra skill install` needs no download, daemon or browser.

use std::path::{Path, PathBuf};

pub const SKILL: &str = include_str!("../../../skills/okyra/SKILL.md");

/// `$CLAUDE_CONFIG_DIR/skills/okyra`, else `~/.claude/skills/okyra`.
pub fn default_dir() -> Option<PathBuf> {
    let base = match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME")?).join(".claude"),
    };
    Some(base.join("skills/okyra"))
}

pub enum Installed {
    Written(PathBuf),
    UpToDate(PathBuf),
}

/// Writes SKILL.md into `dir`. A file there that differs from this build's
/// skill is kept unless `force`, since it may hold the user's own edits.
pub fn install(dir: &Path, force: bool) -> Result<Installed, String> {
    let path = dir.join("SKILL.md");
    match std::fs::read(&path) {
        Ok(bytes) if bytes == SKILL.as_bytes() => return Ok(Installed::UpToDate(path)),
        Ok(_) if !force => {
            return Err(format!(
                "{} differs from this okyra's skill; rerun with --force to replace it",
                path.display()
            ));
        }
        _ => {}
    }
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&path, SKILL))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Installed::Written(path))
}
