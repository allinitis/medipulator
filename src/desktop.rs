//! The file manager's right-click menu. On Linux that's Nautilus's Scripts
//! (see `nautilus`); macOS (Quick Actions) and Windows (Send To) aren't
//! done yet, so there this quietly does nothing and `install` says so.

use anyhow::Result;

#[cfg(all(unix, not(target_os = "macos")))]
pub fn refresh() {
    crate::nautilus::refresh();
}

/// Into the app grid (a desktop entry and icon, for this user) and
/// Nautilus's menu.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn install() -> Result<()> {
    use anyhow::Context as _;
    let exe = std::env::current_exe()?.canonicalize()?;
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| crate::platform::home().join(".local/share"));
    let icon_dir = data.join("icons/hicolor/512x512/apps");
    std::fs::create_dir_all(&icon_dir)?;
    std::fs::write(icon_dir.join("medipulator.png"), ICON).context("writing the icon")?;
    let apps = data.join("applications");
    std::fs::create_dir_all(&apps)?;
    // Exec wants its own quoting: double quotes, with \ " ` $ escaped.
    let quoted: String = exe
        .display()
        .to_string()
        .chars()
        .flat_map(|c| if matches!(c, '"' | '`' | '$' | '\\') { vec!['\\', c] } else { vec![c] })
        .collect();
    let entry = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Medipulator\n\
         Comment=Shrink, trim, convert, caption and send video and sound\n\
         Exec=\"{quoted}\" %F\n\
         Icon=medipulator\n\
         Terminal=false\n\
         Categories=AudioVideo;Video;Audio;\n\
         MimeType={MIME}\n\
         StartupWMClass=medipulator\n"
    );
    std::fs::write(apps.join("medipulator.desktop"), entry).context("writing the app entry")?;
    // Let the desktop notice (both are optional niceties).
    std::process::Command::new("update-desktop-database").arg(&apps).status().ok();
    std::process::Command::new("gtk-update-icon-cache")
        .arg("-q")
        .arg(data.join("icons/hicolor"))
        .stderr(std::process::Stdio::null())
        .status()
        .ok();
    println!("Added Medipulator to the app grid.");
    crate::nautilus::install()
}

#[cfg(all(unix, not(target_os = "macos")))]
const ICON: &[u8] = include_bytes!("../packaging/icons/medipulator.png");

#[cfg(all(unix, not(target_os = "macos")))]
const MIME: &str = "video/mp4;video/quicktime;video/x-matroska;video/webm;video/x-msvideo;video/mpeg;\
                    audio/mpeg;audio/mp4;audio/x-wav;audio/flac;audio/ogg;audio/webm;audio/aac;";

#[cfg(not(all(unix, not(target_os = "macos"))))]
pub fn refresh() {}

#[cfg(not(all(unix, not(target_os = "macos"))))]
pub fn install() -> Result<()> {
    anyhow::bail!("the right-click menu is only made for Nautilus so far; drop files on the window instead")
}
