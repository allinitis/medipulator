//! Places to send things: AllinGallery, or any FTP / FTPS / WebDAV folder.
//!
//! Kept in destinations.json in the settings folder (~/.config/medipulator on
//! Linux); passwords never there,
//! but in the system keyring (Secret Service, Keychain, Credential Manager). Uploads go
//! through curl (same everywhere), AllinGallery through its own uploader
//! (the AllinGallery project's alg-upload.mjs, without its windows).

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use crate::job;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    AllinGallery,
    Ftp,
    /// FTP over TLS (explicit).
    Ftps,
    /// HTTP(S) PUT, e.g. Nextcloud.
    WebDav,
}

impl Kind {
    /// The kinds a new place can be.
    pub const CHOOSABLE: [Kind; 3] = [Kind::Ftp, Kind::Ftps, Kind::WebDav];

    pub fn label(self) -> &'static str {
        match self {
            Kind::AllinGallery => "AllinGallery",
            Kind::Ftp => "FTP",
            Kind::Ftps => "FTPS",
            Kind::WebDav => "WebDAV",
        }
    }

    /// Whether sending asks for a title, tags and a caption.
    pub fn has_details(self) -> bool {
        self == Kind::AllinGallery
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Destination {
    pub name: String,
    pub kind: Kind,
    /// Server (host[:port]), or a full https://… for WebDAV. AllinGallery:
    /// the uploader script.
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub user: String,
    /// Folder on the server.
    #[serde(default)]
    pub folder: String,
    /// Where uploads can be seen on the web, if anywhere: the file's name
    /// is put after it.
    #[serde(default)]
    pub link: String,
}

/// Title, tags and caption, for places that take them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    pub title: String,
    pub tags: String,
    pub caption: String,
}

// ------------------------------------------------------------- the list

fn config_file() -> PathBuf {
    crate::platform::config_dir().join("destinations.json")
}

/// AllinGallery's uploader, where the AllinGallery project keeps it.
fn allingallery_uploader() -> Option<PathBuf> {
    let p = crate::platform::home().join("Documents/PROJECTS/AllinGallery/scripts/desktop/alg-upload.mjs");
    p.exists().then_some(p)
}

/// The places, as saved; the first time, AllinGallery if it's here.
pub fn load() -> Vec<Destination> {
    if let Ok(text) = std::fs::read_to_string(config_file())
        && let Ok(list) = serde_json::from_str(&text)
    {
        return list;
    }
    allingallery_uploader()
        .map(|p| Destination {
            name: "AllinGallery".into(),
            kind: Kind::AllinGallery,
            host: p.to_string_lossy().into_owned(),
            user: String::new(),
            folder: String::new(),
            link: String::new(),
        })
        .into_iter()
        .collect()
}

pub fn save(list: &[Destination]) -> Result<()> {
    let path = config_file();
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(&path, serde_json::to_string_pretty(list)?)?;
    Ok(())
}

// ------------------------------------------------------------ passwords

// Through the system's own keyring: the Secret Service (GNOME Keyring,
// KWallet) on Linux, Keychain on macOS, Credential Manager on Windows.
const SERVICE: &str = "medipulator";

/// The keyring's password for `name`, if it has one.
pub fn password(name: &str) -> Option<String> {
    keyring::Entry::new(SERVICE, name).ok()?.get_password().ok().filter(|p| !p.is_empty())
}

pub fn set_password(name: &str, password: &str) -> Result<()> {
    keyring::Entry::new(SERVICE, name)
        .and_then(|e| e.set_password(password))
        .map_err(|e| anyhow!("the keyring said no: {e}"))
}

pub fn forget_password(name: &str) {
    if let Ok(e) = keyring::Entry::new(SERVICE, name) {
        e.delete_credential().ok();
    }
}

// -------------------------------------------------------------- sending

impl Destination {
    fn url(&self, file_name: Option<&str>) -> Result<String> {
        let host = self.host.trim().trim_end_matches('/');
        if host.is_empty() {
            bail!("{} has no server", self.name);
        }
        let folder = self.folder.trim().trim_matches('/');
        let base = match self.kind {
            Kind::WebDav if host.starts_with("http://") || host.starts_with("https://") => host.to_string(),
            Kind::WebDav => format!("https://{host}"),
            Kind::Ftp | Kind::Ftps => format!("ftp://{}", host.trim_start_matches("ftp://").trim_start_matches("ftps://")),
            Kind::AllinGallery => bail!("not a server"),
        };
        let mut url = if folder.is_empty() { format!("{base}/") } else { format!("{base}/{}/", encode_path(folder)) };
        if let Some(n) = file_name {
            url.push_str(&encode(n));
        }
        Ok(url)
    }

    /// curl, with the login fed through stdin (never on the command line).
    fn curl(&self, password: Option<&str>) -> Result<(Command, String)> {
        let mut cmd = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
        crate::platform::quiet(&mut cmd);
        cmd.args(["--fail", "--show-error", "--connect-timeout", "15", "-K", "-"]);
        if self.kind == Kind::Ftps {
            cmd.arg("--ssl-reqd");
        }
        let mut config = String::new();
        if !self.user.is_empty() {
            let pw = password.map(str::to_owned).or_else(|| password_for(self)).unwrap_or_default();
            let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
            config.push_str(&format!("user = \"{}:{}\"\n", q(&self.user), q(&pw)));
        }
        Ok((cmd, config))
    }

    /// Checks the place can be reached and logged into. `password`: the one
    /// being typed, if any.
    pub fn test(&self, password: Option<&str>) -> Result<()> {
        if self.kind == Kind::AllinGallery {
            return if Path::new(&self.host).exists() { Ok(()) } else { bail!("the uploader isn't at {}", self.host) };
        }
        let (mut cmd, config) = self.curl(password)?;
        let url = self.url(None)?;
        match self.kind {
            Kind::WebDav => cmd.args(["-X", "PROPFIND", "-H", "Depth: 0", "-o", crate::platform::NULL, &url]),
            _ => cmd.args(["--list-only", "-o", crate::platform::NULL, "--ftp-create-dirs", &url]),
        };
        let out = run_with_config(cmd, &config)?;
        if !out.status.success() {
            bail!("{}", last_line(&out.stderr, "couldn't connect"));
        }
        Ok(())
    }

    /// Sends `file`; `progress` 0..1 (None while there's no telling).
    /// Gives the link to it, if there is one.
    pub fn send(&self, file: &Path, details: &Details, mut progress: impl FnMut(Option<f32>)) -> Result<Option<String>> {
        if file.is_dir() {
            return self.send_stems(file, progress);
        }
        if self.kind == Kind::AllinGallery {
            return self.send_allingallery(file, details, progress);
        }
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| anyhow!("no file name"))?;
        let (mut cmd, config) = self.curl(None)?;
        cmd.args(["--progress-bar", "-o", crate::platform::NULL, "-T"]).arg(file);
        if self.kind != Kind::WebDav {
            cmd.arg("--ftp-create-dirs");
        }
        cmd.arg(self.url(Some(&name))?);
        progress(Some(0.0));
        watch(cmd, &config, true, |line| {
            if let Some(p) = percent(line) {
                progress(Some(p / 100.0));
            }
        })?;
        let link = self.link.trim();
        Ok((!link.is_empty()).then(|| format!("{}/{}", link.trim_end_matches('/'), encode(&name))))
    }

    /// Sends a stems folder (the page and its MP3s, not the WAVs) into a
    /// folder of its own, named after the song. A folder of that name
    /// that isn't a stems folder is left alone. Gives the page's link.
    fn send_stems(&self, dir: &Path, mut progress: impl FnMut(Option<f32>)) -> Result<Option<String>> {
        if self.kind == Kind::AllinGallery {
            bail!("AllinGallery takes files: send stems to an FTP or WebDAV place");
        }
        if !crate::stems::is_stems(dir) {
            bail!("only a stems folder can be sent as a folder");
        }
        let name = crate::stems::web_name(dir);
        progress(None);
        if let Some(there) = self.listing(&name)?
            && !there.iter().any(|f| f == "stems.json")
            && there.iter().any(|f| f != "." && f != "..")
        {
            bail!("there's already a folder called \"{name}\" there, and it isn't stems: rename the stems folder first");
        }
        if self.kind == Kind::WebDav {
            for folder in [name.clone(), format!("{name}/audio")] {
                self.mkcol(&folder)?;
            }
        }
        let files = crate::stems::web_files(dir)?;
        let total: u64 = files.iter().map(|(_, p)| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)).sum::<u64>().max(1);
        let mut done = 0u64;
        progress(Some(0.0));
        for (rel, path) in &files {
            let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            let before = done;
            self.put(&format!("{name}/{rel}"), path, |p| {
                progress(Some((before as f32 + size as f32 * p) / total as f32));
            })?;
            done += size;
            progress(Some(done as f32 / total as f32));
        }
        // The song is up; the list of songs is a bonus, so it can't fail
        // the send.
        progress(None);
        let sent = std::fs::read_to_string(dir.join("stems.json")).ok().map(|j| (name.clone(), j));
        if let Err(e) = self.refresh_gallery(sent) {
            eprintln!("medipulator: the stems gallery wasn't updated: {e:#}");
        }
        let link = self.link.trim();
        Ok((!link.is_empty()).then(|| format!("{}/{}/", link.trim_end_matches('/'), encode(&name))))
    }

    /// Uploads `file` to `rel` inside the place's folder; `progress` 0..1.
    fn put(&self, rel: &str, file: &Path, mut progress: impl FnMut(f32)) -> Result<()> {
        let (mut cmd, config) = self.curl(None)?;
        cmd.args(["--progress-bar", "-o", crate::platform::NULL, "-T"]).arg(file);
        if self.kind != Kind::WebDav {
            cmd.arg("--ftp-create-dirs");
        }
        cmd.arg(self.url_at(rel)?);
        watch(cmd, &config, true, |line| {
            if let Some(p) = percent(line) {
                progress(p / 100.0);
            }
        })
    }

    /// The text of `rel` inside the place's folder, or None if it isn't
    /// there.
    fn fetch(&self, rel: &str) -> Result<Option<String>> {
        let (mut cmd, config) = self.curl(None)?;
        cmd.args(["-s", "--max-time", "30"]).arg(self.url_at(rel)?);
        let out = run_with_config(cmd, &config)?;
        Ok(out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned()))
    }

    /// Rewrites the place's list of stems songs, and its gallery page
    /// unless an index.html that isn't the gallery is there (that's left
    /// alone). The list comes from the folders there now; if the place
    /// won't list its folder (some WebDAV servers answer with their
    /// index.html), from the old list plus `sent`, the song just sent (its
    /// folder there, its stems.json).
    pub fn refresh_gallery(&self, sent: Option<(String, String)>) -> Result<usize> {
        use crate::stems::{GALLERY, GALLERY_INDEX, GALLERY_MARK, gallery_entry};
        let names = self.listing("")?;
        let mut songs = Vec::new();
        match &names {
            Some(names) => {
                for n in names.iter().filter(|n| !n.contains('.') && *n != "audio") {
                    if let Some(entry) = self.fetch(&format!("{n}/stems.json"))?.and_then(|j| gallery_entry(n, &j)) {
                        songs.push(entry);
                    }
                }
            }
            None => {
                let Some((folder, json)) = &sent else { bail!("couldn't list the place's folder") };
                let old = self.fetch(GALLERY_INDEX)?.and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok());
                if let Some(list) = old.as_ref().and_then(|v| v.get("songs")).and_then(|s| s.as_array()) {
                    songs.extend(list.iter().filter(|s| s.get("folder").and_then(|f| f.as_str()) != Some(folder)).cloned());
                }
                songs.extend(gallery_entry(folder, json));
            }
        }
        let count = songs.len();
        let dir = std::env::temp_dir().join(format!("medipulator-gallery-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let result = (|| {
            let list = dir.join(GALLERY_INDEX);
            std::fs::write(&list, crate::stems::gallery_index(songs))?;
            self.put(GALLERY_INDEX, &list, |_| {})?;
            // Whether one is there comes from the listing: a fetch that
            // failed mustn't count as "no page", and so be written over.
            // Without a listing, only a page seen to be ours is.
            let seen_ours = || -> Result<bool> { Ok(self.fetch("index.html")?.is_some_and(|p| p.contains(GALLERY_MARK))) };
            let ours = match &names {
                Some(names) => !names.iter().any(|n| n == "index.html") || seen_ours()?,
                None => seen_ours()?,
            };
            if ours {
                let page = dir.join("index.html");
                std::fs::write(&page, GALLERY)?;
                self.put("index.html", &page, |_| {})?;
            }
            Ok(count)
        })();
        std::fs::remove_dir_all(&dir).ok();
        result
    }

    /// The place's folder, then `rel` (a path inside it, each part encoded).
    fn url_at(&self, rel: &str) -> Result<String> {
        Ok(format!("{}{}", self.url(None)?, encode_path(rel)))
    }

    /// What's in the folder `rel`, or None if it isn't there.
    fn listing(&self, rel: &str) -> Result<Option<Vec<String>>> {
        let (mut cmd, config) = self.curl(None)?;
        let url = if rel.is_empty() { self.url(None)? } else { format!("{}/", self.url_at(rel)?) };
        match self.kind {
            Kind::WebDav => cmd.args(["-X", "PROPFIND", "-H", "Depth: 1", &url]),
            _ => cmd.args(["--list-only", &url]),
        };
        let out = run_with_config(cmd, &config)?;
        if !out.status.success() {
            // Not there (or not readable: the upload will say which).
            return Ok(None);
        }
        let text = String::from_utf8_lossy(&out.stdout);
        Ok(Some(match self.kind {
            // Each <d:href>…</d:href>'s last part.
            Kind::WebDav => text
                .split("href>")
                .filter_map(|h| h.split('<').next())
                .map(|h| h.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string())
                .filter(|h| !h.is_empty())
                .collect(),
            _ => text.lines().map(|l| l.trim().rsplit('/').next().unwrap_or("").to_string()).filter(|l| !l.is_empty()).collect(),
        }))
    }

    /// Makes a WebDAV folder; one that's there already is fine.
    fn mkcol(&self, rel: &str) -> Result<()> {
        let (cmd, config) = self.curl(None)?;
        let mut args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        // --fail would turn "already there" (405) into an error.
        args.retain(|a| a != "--fail");
        let mut c = Command::new(cmd.get_program());
        crate::platform::quiet(&mut c);
        c.args(args).args(["-o", crate::platform::NULL, "-w", "%{http_code}", "-X", "MKCOL"]).arg(format!("{}/", self.url_at(rel)?));
        let out = run_with_config(c, &config)?;
        let code = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !matches!(code.as_str(), "201" | "405" | "301") {
            bail!("couldn't make the folder {rel} there ({})", if code.is_empty() { last_line(&out.stderr, "no answer") } else { code });
        }
        Ok(())
    }

    fn send_allingallery(&self, file: &Path, d: &Details, mut progress: impl FnMut(Option<f32>)) -> Result<Option<String>> {
        let mut cmd = Command::new("node");
        crate::platform::quiet(&mut cmd);
        cmd.arg(&self.host).arg("--cli");
        for (flag, value) in [("--title", &d.title), ("--tags", &d.tags), ("--caption", &d.caption)] {
            if !value.trim().is_empty() {
                cmd.args([flag, value.trim()]);
            }
        }
        cmd.arg(file);
        progress(None);
        let mut link = None;
        let mut nothing_new = false;
        let mut asked_password = false;
        let result = watch(cmd, "", false, |line| {
            if let Some(p) = percent(line) {
                progress(Some(p / 100.0));
            }
            if let Some(l) = line.split("Link copied:").nth(1) {
                link = Some(l.trim().to_string());
            }
            nothing_new |= line.contains("Nothing new to upload");
            asked_password |= line.contains("password:");
        });
        if asked_password {
            bail!("AllinGallery wants signing in again: upload once from Nautilus's own AllinGallery script");
        }
        result?;
        if nothing_new {
            bail!("already in AllinGallery");
        }
        Ok(link)
    }
}

fn password_for(d: &Destination) -> Option<String> {
    password(&d.name)
}

fn run_with_config(mut cmd: Command, config: &str) -> Result<std::process::Output> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("couldn't run curl")?;
    child.stdin.take().unwrap().write_all(config.as_bytes())?;
    Ok(child.wait_with_output()?)
}

/// Runs `cmd` (config on stdin), calling `line` for each line or progress
/// update it writes (on stderr if `progress_on_stderr`, else stdout), and
/// stopping it if the job is stopped.
fn watch(mut cmd: Command, config: &str, progress_on_stderr: bool, mut line: impl FnMut(&str)) -> Result<()> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("couldn't start the upload")?;
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(config.as_bytes()).ok();
    drop(stdin);
    let (watched, other) = if progress_on_stderr {
        (Box::new(child.stderr.take().unwrap()) as Box<dyn std::io::Read + Send>, Box::new(child.stdout.take().unwrap()) as Box<dyn std::io::Read + Send>)
    } else {
        (Box::new(child.stdout.take().unwrap()) as _, Box::new(child.stderr.take().unwrap()) as _)
    };
    // Lines arrive through a channel so the stop flag is checked even when
    // nothing's being written.
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let reader = std::thread::spawn(move || {
        let mut watched = watched;
        let mut buf = [0u8; 4096];
        let mut acc = String::new();
        while let Ok(n) = watched.read(&mut buf) {
            if n == 0 {
                break;
            }
            acc.push_str(&String::from_utf8_lossy(&buf[..n]));
            while let Some(i) = acc.find(['\r', '\n']) {
                let l: String = acc.drain(..=i).collect();
                if tx.send(l.trim().to_string()).is_err() {
                    return;
                }
            }
        }
        if !acc.trim().is_empty() {
            tx.send(acc.trim().to_string()).ok();
        }
    });
    let errors = std::thread::spawn(move || {
        let mut other = other;
        let mut s = String::new();
        other.read_to_string(&mut s).ok();
        s
    });
    let mut all = Vec::new();
    loop {
        match rx.recv_timeout(std::time::Duration::from_millis(150)) {
            Ok(l) => {
                if !l.is_empty() {
                    line(&l);
                    all.push(l);
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if job::stopped() {
            child.kill().ok();
            child.wait().ok();
            bail!(job::STOPPED);
        }
    }
    reader.join().ok();
    let status = child.wait()?;
    let errors = errors.join().unwrap_or_default();
    if !status.success() {
        let joined = format!("{}\n{}", all.join("\n"), errors);
        bail!("{}", last_line(joined.as_bytes(), "the upload failed"));
    }
    Ok(())
}

/// curl's words, in plainer ones.
fn friendly(e: String) -> String {
    let code = e.strip_prefix('(').and_then(|r| r.split(')').next()).and_then(|c| c.parse::<u32>().ok());
    let plain = match code {
        Some(6) => "can't find that server",
        Some(7) => "the server didn't answer",
        Some(28) => "the server took too long",
        Some(9) => "that folder isn't there (or can't be made)",
        Some(35) | Some(60) => "the secure connection failed",
        Some(64) => "that server doesn't do FTPS",
        Some(67) => "wrong user or password",
        Some(22) if e.contains("401") || e.contains("403") => "wrong user or password",
        Some(22) if e.contains("404") => "that address isn't there",
        _ => return e,
    };
    plain.to_string()
}

fn last_line(bytes: &[u8], fallback: &str) -> String {
    friendly(last_line_raw(bytes, fallback))
}

fn last_line_raw(bytes: &[u8], fallback: &str) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#') && percent(l).is_none())
        .unwrap_or(fallback)
        .trim_start_matches("curl: ")
        .to_string()
}

/// "45.3%" or "45%  message" → 45.3.
fn percent(line: &str) -> Option<f32> {
    line.split_whitespace().find_map(|w| w.strip_suffix('%')?.parse().ok())
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn encode_path(s: &str) -> String {
    s.split('/').map(encode).collect::<Vec<_>>().join("/")
}
