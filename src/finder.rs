use anyhow::{Result, bail};
use std::path::Path;
use std::process::Command;

const SCRIPT: &str = r#"on run argv
    tell application "Finder"
        set w to container window of (POSIX file (item 1 of argv) as alias)
        set lv to list view options of w
        set sort column of lv to column id modification date column of lv
        set arrangement of icon view options of w to arranged by modification date
    end tell
end run"#;

/// Asks Finder to sort `dir` by date modified, in list and icon view.
pub fn sort_by_date(dir: &Path) -> Result<()> {
    let out = Command::new("osascript")
        .args(["-e", SCRIPT])
        .arg(dir)
        .output()?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}
