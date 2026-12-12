//! Updates from GitHub's latest release, from inside the app.
//!
//! Once a day (never in a build run from a cargo `target` folder, nor with
//! MEDIPULATOR_UPDATES=0) it reads the release's `version.txt`. If that's
//! newer, the studio offers it; one click downloads this system's package
//! and its `.sig`, checks the signature against the key built in here,
//! swaps the app in place and restarts it. Nothing is sent but the request.
//!
//! The packages are signed on GitHub's machines (`medipulator sign`, with
//! the private key in the repository's MEDIPULATOR_SIGNING_KEY secret): a
//! download that isn't signed by it is never installed.

use anyhow::{Context as _, Result, anyhow, bail};
use ed25519_dalek::{Signature, Signer as _, SigningKey, Verifier as _, VerifyingKey};
use sha2::{Digest as _, Sha256};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The release signing key's public half.
const PUBLIC_KEY: &str = "cae2b133da0f5ae551f8f340114d7077aea94c6ea8390cf349ff40b207ba8eae";

const LATEST: &str = "https://github.com/allinitis/medipulator/releases/latest/download";

/// How often to look.
const EVERY: Duration = Duration::from_secs(20 * 3600);

/// Where releases come from (MEDIPULATOR_UPDATE_URL to try it on a folder).
fn base() -> String {
    std::env::var("MEDIPULATOR_UPDATE_URL").unwrap_or_else(|_| LATEST.into())
}

/// This version (MEDIPULATOR_PRETEND_VERSION to try updating).
pub fn current() -> String {
    std::env::var("MEDIPULATOR_PRETEND_VERSION").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").into())
}

/// This system's package in a release.
fn asset() -> Option<&'static str> {
    if cfg!(target_os = "linux") && cfg!(target_arch = "x86_64") {
        Some("medipulator-linux-x86_64.tar.gz")
    } else if cfg!(target_os = "macos") && cfg!(target_arch = "aarch64") {
        Some("Medipulator-macos-arm64.dmg")
    } else if cfg!(windows) {
        Some("Medipulator-windows.zip")
    } else {
        None
    }
}

/// Whether this copy can update itself: an installed one, of a system
/// releases are made for, in a folder it may write to.
pub fn possible() -> bool {
    if std::env::var("MEDIPULATOR_UPDATES").is_ok_and(|v| v == "0") || asset().is_none() {
        return false;
    }
    let Ok(exe) = std::env::current_exe().and_then(|e| e.canonicalize()) else { return false };
    // A build of the source: cargo's, not an installed one.
    if std::env::var_os("MEDIPULATOR_UPDATE_URL").is_none() && exe.components().any(|c| c.as_os_str() == "target") {
        return false;
    }
    let Ok(place) = target(&exe) else { return false };
    let dir = place.parent().unwrap_or(&place);
    let probe = dir.join(".medipulator-write-test");
    let ok = std::fs::write(&probe, b"").is_ok();
    std::fs::remove_file(&probe).ok();
    ok
}

/// "0.2.10" → [0, 2, 10].
fn parts(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches('v').split(['.', '-']).map_while(|p| p.parse().ok()).collect()
}

pub fn newer(theirs: &str, ours: &str) -> bool {
    let (a, b) = (parts(theirs), parts(ours));
    !a.is_empty() && a > b
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Seen {
    /// Seconds since 1970 of the last look.
    checked: u64,
    /// The latest version then.
    latest: Option<String>,
}

fn seen_path() -> PathBuf {
    crate::platform::config_dir().join("update.json")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A newer version, if there is one: from the last look if it was recent,
/// else by asking (blocking: run it off the main thread).
pub fn check() -> Option<String> {
    if !possible() {
        return None;
    }
    let seen: Seen = std::fs::read(seen_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let latest = if now().saturating_sub(seen.checked) < EVERY.as_secs() && std::env::var_os("MEDIPULATOR_UPDATE_URL").is_none() {
        seen.latest
    } else {
        let latest = fetch_text(&format!("{}/version.txt", base())).ok().map(|v| v.trim().to_string());
        // A failed look waits a day too: no hammering while offline.
        let seen = Seen { checked: now(), latest: latest.clone() };
        std::fs::create_dir_all(crate::platform::config_dir()).ok();
        std::fs::write(seen_path(), serde_json::to_vec(&seen).unwrap_or_default()).ok();
        latest
    };
    latest.filter(|v| newer(v, &current()))
}

fn curl() -> Command {
    let mut cmd = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    crate::platform::quiet(&mut cmd);
    cmd
}

fn fetch_text(url: &str) -> Result<String> {
    let out = curl().args(["-fsSL", "--max-time", "20", url]).output().context("couldn't run curl")?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let text = String::from_utf8(out.stdout)?;
    if text.len() > 64 {
        bail!("not a version");
    }
    Ok(text)
}

fn digest(path: &Path) -> Result<[u8; 32]> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().into())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Result<Vec<u8>> {
    let s = s.trim();
    if s.len() % 2 != 0 {
        bail!("odd length");
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|e| anyhow!(e))).collect()
}

/// Whether `file` was signed by the release key (its `.sig` beside it).
pub fn verify(file: &Path, sig: &Path) -> Result<()> {
    verify_with(PUBLIC_KEY, file, sig)
}

fn verify_with(public: &str, file: &Path, sig: &Path) -> Result<()> {
    let key: [u8; 32] = unhex(public)?.try_into().map_err(|_| anyhow!("bad key"))?;
    let key = VerifyingKey::from_bytes(&key)?;
    let sig: [u8; 64] = unhex(&std::fs::read_to_string(sig)?)?.try_into().map_err(|_| anyhow!("bad signature"))?;
    key.verify(&digest(file)?, &Signature::from_bytes(&sig)).map_err(|_| anyhow!("its signature doesn't match: not installing it"))
}

/// `medipulator keygen`: a new key pair; the private half to `out`.
pub fn keygen(out: &Path) -> Result<String> {
    let mut seed = [0u8; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut seed)?;
    let key = SigningKey::from_bytes(&seed);
    std::fs::write(out, hex(&seed) + "\n")?;
    Ok(hex(key.verifying_key().as_bytes()))
}

/// `medipulator sign FILE`: FILE.sig, with MEDIPULATOR_SIGNING_KEY.
pub fn sign(file: &Path) -> Result<PathBuf> {
    let seed: [u8; 32] = unhex(&std::env::var("MEDIPULATOR_SIGNING_KEY").context("MEDIPULATOR_SIGNING_KEY isn't set")?)?
        .try_into()
        .map_err(|_| anyhow!("bad key"))?;
    let key = SigningKey::from_bytes(&seed);
    if hex(key.verifying_key().as_bytes()) != PUBLIC_KEY {
        bail!("that key isn't the one this build trusts");
    }
    let sig = key.sign(&digest(file)?);
    let out = PathBuf::from(format!("{}.sig", file.display()));
    std::fs::write(&out, hex(&sig.to_bytes()) + "\n")?;
    Ok(out)
}

/// What gets replaced: the executable, or on a Mac the whole .app.
fn target(exe: &Path) -> Result<PathBuf> {
    if cfg!(target_os = "macos") {
        let app = exe.ancestors().nth(3).ok_or_else(|| anyhow!("not in an app"))?;
        if app.extension().is_some_and(|e| e == "app") {
            return Ok(app.to_path_buf());
        }
        bail!("not in an app");
    }
    Ok(exe.to_path_buf())
}

fn run(cmd: &mut Command) -> Result<()> {
    crate::platform::quiet(cmd);
    let out = cmd.output().with_context(|| format!("couldn't run {:?}", cmd.get_program()))?;
    if !out.status.success() {
        bail!("{:?} failed: {}", cmd.get_program(), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

/// Downloads, checks and puts in place `version`; returns what to start.
/// `progress` hears 0..1 of the download.
pub fn install(version: &str, progress: impl FnMut(f32)) -> Result<PathBuf> {
    let name = asset().ok_or_else(|| anyhow!("no releases for this system"))?;
    let exe = std::env::current_exe()?.canonicalize()?;
    let place = target(&exe)?;
    let work = std::env::temp_dir().join(format!("medipulator-update-{}", std::process::id()));
    std::fs::remove_dir_all(&work).ok();
    std::fs::create_dir_all(&work)?;
    let result = (|| {
        let pkg = work.join(name);
        let sig = work.join(format!("{name}.sig"));
        crate::speech::download(&format!("{}/{name}", base()), &pkg, progress)?;
        crate::speech::download(&format!("{}/{name}.sig", base()), &sig, |_| {})?;
        verify(&pkg, &sig)?;
        let unpacked = work.join("new");
        std::fs::create_dir_all(&unpacked)?;
        swap(&pkg, &unpacked, &place, version)
    })();
    std::fs::remove_dir_all(&work).ok();
    result
}

#[cfg(all(unix, not(target_os = "macos")))]
fn swap(pkg: &Path, unpacked: &Path, place: &Path, _version: &str) -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    run(Command::new("tar").arg("-xzf").arg(pkg).arg("-C").arg(unpacked))?;
    let new = unpacked.join("medipulator-linux-x86_64/medipulator");
    // It must start here before it replaces anything (glibc, say).
    run(Command::new(&new).arg("--help"))?;
    let beside = place.with_extension("new");
    std::fs::copy(&new, &beside)?;
    std::fs::set_permissions(&beside, std::fs::Permissions::from_mode(0o755))?;
    // A running program's file can be replaced: it keeps the old one open.
    std::fs::rename(&beside, place)?;
    Ok(place.to_path_buf())
}

#[cfg(target_os = "macos")]
fn swap(pkg: &Path, unpacked: &Path, place: &Path, _version: &str) -> Result<PathBuf> {
    let vol = unpacked.join("vol");
    run(Command::new("hdiutil").args(["attach", "-nobrowse", "-readonly", "-mountpoint"]).arg(&vol).arg(pkg))?;
    let beside = place.with_extension("app.new");
    std::fs::remove_dir_all(&beside).ok();
    let copied = run(Command::new("ditto").arg(vol.join("Medipulator.app")).arg(&beside));
    run(Command::new("hdiutil").args(["detach", "-quiet"]).arg(&vol)).ok();
    copied?;
    Command::new("xattr").args(["-dr", "com.apple.quarantine"]).arg(&beside).output().ok();
    let old = place.with_extension("app.old");
    std::fs::remove_dir_all(&old).ok();
    std::fs::rename(place, &old)?;
    if let Err(e) = std::fs::rename(&beside, place) {
        std::fs::rename(&old, place).ok();
        return Err(e.into());
    }
    std::fs::remove_dir_all(&old).ok();
    Ok(place.to_path_buf())
}

#[cfg(windows)]
fn swap(pkg: &Path, unpacked: &Path, place: &Path, _version: &str) -> Result<PathBuf> {
    // Windows 10's own tar reads zips.
    run(Command::new("tar.exe").arg("-xf").arg(pkg).arg("-C").arg(unpacked))?;
    let from = unpacked.join("Medipulator-windows");
    let dir = place.parent().ok_or_else(|| anyhow!("no folder"))?;
    for entry in std::fs::read_dir(&from)? {
        let entry = entry?;
        let to = dir.join(entry.file_name());
        // A running .exe can't be overwritten, but it can be moved aside;
        // the next start clears what's left (`tidy`).
        if to.exists() {
            let old = PathBuf::from(format!("{}.old", to.display()));
            std::fs::remove_file(&old).ok();
            std::fs::rename(&to, &old)?;
        }
        std::fs::copy(entry.path(), &to)?;
    }
    Ok(dir.join(place.file_name().unwrap_or_default()))
}

/// At start: what an update on Windows left behind.
pub fn tidy() {
    #[cfg(windows)]
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path().extension().is_some_and(|x| x == "old") {
                std::fs::remove_file(e.path()).ok();
            }
        }
    }
}

/// Starts the new version (the caller then quits).
pub fn restart(place: &Path) -> Result<()> {
    if cfg!(target_os = "macos") {
        Command::new("open").arg("-n").arg(place).spawn()?;
    } else {
        Command::new(place).spawn()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("0.2.0", "0.1.0"));
        assert!(newer("v0.10.0", "0.9.3"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(!newer("0.1.0", "0.2.0"));
        assert!(!newer("<html>", "0.1.0"));
    }

    #[test]
    fn only_the_right_key_passes() {
        let dir = std::env::temp_dir().join(format!("medipulator-sigtest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("pkg");
        std::fs::write(&file, b"the package").unwrap();
        let key = SigningKey::from_bytes(&[7u8; 32]);
        let public = hex(key.verifying_key().as_bytes());
        let sig = dir.join("pkg.sig");
        std::fs::write(&sig, hex(&key.sign(&digest(&file).unwrap()).to_bytes())).unwrap();
        assert!(verify_with(&public, &file, &sig).is_ok());
        // Another key, or a changed file: refused.
        let other = hex(SigningKey::from_bytes(&[8u8; 32]).verifying_key().as_bytes());
        assert!(verify_with(&other, &file, &sig).is_err());
        std::fs::write(&file, b"the package, changed").unwrap();
        assert!(verify_with(&public, &file, &sig).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }
}
