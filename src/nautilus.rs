//! Nautilus integration: a "Medipulator" folder in the Scripts menu, one
//! script per verb, each starting the little bubble. The user's own scripts
//! beside it are never touched.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use anyhow::{Context as _, Result};

use crate::job::nautilus_scripts_dir;
use crate::verbs;

const MARK: &str = "# Written by Medipulator (medipulator install-nautilus); rewritten on reinstall.";

/// If the menu is installed, rewrites it (quietly) so it always matches this
/// build: new verbs appear, and it points at wherever this binary is.
pub fn refresh() {
    if nautilus_scripts_dir().join("Medipulator").is_dir() {
        let _ = write_all(false);
    }
}

pub fn install() -> Result<()> {
    write_all(true)
}

fn write_all(verbose: bool) -> Result<()> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let dir = nautilus_scripts_dir().join("Medipulator");
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;

    // Remove our own old scripts (a verb may have been renamed), nothing else.
    for entry in std::fs::read_dir(&dir)?.flatten() {
        let ours = std::fs::read_to_string(entry.path()).is_ok_and(|s| s.contains(MARK));
        if ours {
            std::fs::remove_file(entry.path()).ok();
        }
    }

    let quoted = shell_quote(&exe);
    write_script(&dir.join("Open in Medipulator"), &format!("exec {quoted} \"$@\""))?;
    for verb in verbs::all() {
        write_script(&dir.join(verb.script_name()), &format!("exec {quoted} run {} \"$@\"", verb.id()))?;
    }
    // Each place too ("Send to AllinGallery" …), without details: the
    // title comes from the file name.
    for d in crate::dest::load() {
        let file = format!("Send to {}", d.name.replace('/', "-"));
        let arg = format!("'send:{}'", d.name.to_lowercase().replace('\'', r"'\''"));
        write_script(&dir.join(file), &format!("exec {quoted} run {arg} \"$@\""))?;
    }
    if verbose {
        println!("Installed into {}", dir.display());
        println!("Right-click files → Scripts → Medipulator.");
    }
    Ok(())
}

fn write_script(path: &Path, body: &str) -> Result<()> {
    if path.exists() && !std::fs::read_to_string(path).is_ok_and(|s| s.contains(MARK)) {
        eprintln!("Left alone (not ours): {}", path.display());
        return Ok(());
    }
    std::fs::write(path, format!("#!/bin/sh\n{MARK}\n{body}\n"))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

fn shell_quote(p: &Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', r"'\''"))
}
