//! The few things done differently on Linux, macOS and Windows: finding
//! ffmpeg, showing a file in the file manager, opening a link, a
//! notification, background priority, and where settings and models live.
//!
//! Linux is what's tested day to day; the macOS and Windows branches are
//! written to their documented behaviour and want trying on those systems.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A command for one of the tools Medipulator drives (ffmpeg, ffprobe):
/// the copy shipped beside Medipulator if there is one (a packaged app),
/// otherwise whatever's on the PATH.
pub fn tool(name: &str) -> Command {
    let mut c = Command::new(tool_path(name));
    quiet(&mut c);
    c
}

pub fn tool_path(name: &str) -> PathBuf {
    let file = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    if let Ok(exe) = std::env::current_exe() {
        let dir = exe.parent().unwrap_or(Path::new("."));
        // Beside the binary; in a macOS bundle, Contents/Resources/bin.
        for place in [dir.join(&file), dir.join("bin").join(&file), dir.join("../Resources/bin").join(&file)] {
            if place.is_file() {
                return place;
            }
        }
    }
    // An app started from the Dock doesn't see the shell's PATH, so look
    // where Homebrew puts things.
    #[cfg(target_os = "macos")]
    for dir in ["/opt/homebrew/bin", "/usr/local/bin"] {
        let place = Path::new(dir).join(&file);
        if place.is_file() {
            return place;
        }
    }
    PathBuf::from(file)
}

/// The file that swallows output: ffmpeg's first pass, curl's answers.
pub const NULL: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

/// What to say when ffmpeg can't be found.
pub fn no_ffmpeg() -> String {
    let how = if cfg!(target_os = "macos") {
        "install it with Homebrew: brew install ffmpeg"
    } else if cfg!(windows) {
        "put ffmpeg.exe and ffprobe.exe beside Medipulator.exe, or install it: winget install ffmpeg"
    } else {
        "install it from your system's packages (dnf/apt install ffmpeg)"
    };
    format!("Medipulator needs ffmpeg, and can't find it: {how}")
}

/// Like `tool`, at low priority when `low` (background work that mustn't
/// starve playback).
pub fn tool_low(name: &str, low: bool) -> Command {
    #[cfg(unix)]
    if low {
        let mut c = Command::new("nice");
        c.args(["-n", "12"]).arg(tool_path(name));
        return c;
    }
    #[allow(unused_mut)]
    let mut c = tool(name);
    #[cfg(windows)]
    if low {
        use std::os::windows::process::CommandExt as _;
        // creation_flags replaces what quiet() set, so keep the no-window
        // flag alongside: without it every background ffmpeg flashes a
        // console window.
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        c.creation_flags(BELOW_NORMAL_PRIORITY_CLASS | CREATE_NO_WINDOW);
    }
    let _ = low;
    c
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Hides the console window a command would otherwise flash on Windows.
pub fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Shows `path` selected in the file manager.
pub fn reveal(path: &Path) {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg("-R").arg(&path).spawn().ok();
    }
    #[cfg(windows)]
    {
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(&path);
        Command::new("explorer").arg(arg).spawn().ok();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // The FileManager1 D-Bus call selects the file (Nautilus, Dolphin,
        // Nemo…); failing that, just open its folder.
        let shown = Command::new("dbus-send")
            .args([
                "--session",
                "--dest=org.freedesktop.FileManager1",
                "--type=method_call",
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1.ShowItems",
                &format!("array:string:{}", file_uri(&path)),
                "string:",
            ])
            .status()
            .is_ok_and(|s| s.success());
        if !shown && let Some(dir) = path.parent() {
            Command::new("xdg-open").arg(dir).spawn().ok();
        }
    }
}

/// Opens a link (or a file) with what the system uses for it.
pub fn open(target: &str) {
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(target);
        c
    };
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", "", target]);
        quiet(&mut c);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(target);
        c
    };
    cmd.spawn().ok();
}

/// A desktop notification.
pub fn notify(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    {
        let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!("display notification \"{}\" with title \"{}\"", q(body), q(title));
        Command::new("osascript").args(["-e", &script]).spawn().ok();
    }
    #[cfg(windows)]
    {
        // No notification without an installed app identity; the bubble
        // shows the result anyway.
        let _ = (title, body);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("notify-send")
            .args(["--app-name=Medipulator", "--icon=video-x-generic", title, body])
            .spawn()
            .ok();
    }
}

/// Where settings go.
pub fn config_dir() -> PathBuf {
    if let Some(d) = xdg("XDG_CONFIG_HOME") {
        return d.join("medipulator");
    }
    #[cfg(target_os = "macos")]
    return home().join("Library/Application Support/Medipulator");
    #[cfg(windows)]
    return std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(home).join("Medipulator");
    #[cfg(all(unix, not(target_os = "macos")))]
    return home().join(".config/medipulator");
}

/// Where downloaded models go.
pub fn data_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    return home().join("Library/Application Support/Medipulator");
    #[cfg(windows)]
    return std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(home).join("Medipulator");
    #[cfg(all(unix, not(target_os = "macos")))]
    return xdg_data().join("medipulator");
}

/// An XDG folder variable, if it's set to something (empty counts as unset,
/// as the spec says).
pub fn xdg(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// ~/.local/share, or wherever XDG_DATA_HOME says.
pub fn xdg_data() -> PathBuf {
    xdg("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local/share"))
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn file_uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt as _;
    let mut uri = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}
