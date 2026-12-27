// Updating from the app: the latest GitHub Release is downloaded, checked against the SHA-256
// that GitHub publishes for the file, and put where the exe runs; the new exe then starts when
// this one has closed. The exe is not signed: what it relies on is HTTPS to github.com and that
// digest, and it installs nothing whose digest is missing.
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::link;
use crate::model::release_of;
use crate::relaunch;
use crate::winutil::{sha256, write_synced};

/// Where a release file can come from: this project's Releases, nowhere else.
const ASSETS: &str = "https://github.com/Augaton/bruitage/releases/download/";
/// The latest Release, as the API of GitHub describes it.
const LATEST: &str = "https://api.github.com/repos/Augaton/bruitage/releases/latest";
/// The page of a Release on GitHub, where its news are.
const TAG_PAGE: &str = "https://github.com/Augaton/bruitage/releases/tag/v";
/// The exe is about 15 MB; far more than that is not this app.
const MAX_SIZE: usize = 64 * 1024 * 1024;

/// Where an update is, for the window to tell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    /// `got` of `total` bytes are in.
    Downloading { got: usize, total: usize },
    /// The SHA-256 of the file is compared with the one GitHub publishes.
    Checking,
    /// The new exe is put in place, and seen to start.
    Installing,
    /// The new exe is started; this window closes.
    Restarting,
}

/// A version published on GitHub.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String, // "0.10.29"
    /// The exe, when the release says enough to install it safely; otherwise only the page of
    /// the release can be offered.
    pub asset: Option<Asset>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    url: String,
    size: usize,
    sha256: String, // upper-case hex
}

/// Asks GitHub for the latest Release.
pub fn latest() -> Result<Release, String> {
    let response = link::get(LATEST, 1024 * 1024)?;
    let json = serde_json::from_slice(&response.body).map_err(|_| "réponse illisible")?;
    Release::from_api(&json).ok_or_else(|| "réponse inattendue".into())
}

/// The page of a version on GitHub.
pub fn page(version: &str) -> String {
    format!("{TAG_PAGE}{version}")
}

impl Release {
    /// From the answer of `releases/latest`. A tag that is not a version (dotted numbers, a "v"
    /// before them at most) is no release: the version names the exe that is written to disk.
    pub fn from_api(json: &Value) -> Option<Release> {
        let tag = json["tag_name"].as_str()?;
        let version = tag.strip_prefix('v').unwrap_or(tag);
        if !dotted(version) {
            return None;
        }
        let version = version.to_string();
        let name = format!("Bruitage-{version}.exe");
        let asset = json["assets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|a| a["name"].as_str() == Some(name.as_str()))
            .and_then(Asset::from_api);
        Some(Release { version, asset })
    }
}

impl Asset {
    fn from_api(json: &Value) -> Option<Asset> {
        let url = json["browser_download_url"].as_str()?;
        let size = usize::try_from(json["size"].as_u64()?).ok()?;
        let sha256 = json["digest"].as_str()?.strip_prefix("sha256:")?;
        let hex = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
        (url.starts_with(ASSETS) && (1..=MAX_SIZE).contains(&size) && hex).then(|| Asset {
            url: url.to_string(),
            size,
            sha256: sha256.to_ascii_uppercase(),
        })
    }

    /// The exe, downloaded and checked. `stage` is told how it goes.
    fn fetch(&self, stage: &dyn Fn(Stage)) -> Result<Vec<u8>, String> {
        let total = self.size;
        let got = |got: usize| stage(Stage::Downloading { got, total });
        got(0);
        let bytes = link::get_with_progress(&self.url, MAX_SIZE, &got)?.body;
        stage(Stage::Checking);
        self.verify(&bytes)?;
        Ok(bytes)
    }

    /// The file received is the one the release describes, and a program.
    fn verify(&self, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() != self.size || !bytes.starts_with(b"MZ") {
            return Err("le fichier reçu n’est pas celui de la version".into());
        }
        if sha256(bytes) != self.sha256 {
            return Err("le fichier reçu est altéré (somme de contrôle différente)".into());
        }
        Ok(())
    }
}

/// Numbers separated by dots, "0.10.28": what a version looks like.
fn dotted(version: &str) -> bool {
    version
        .split('.')
        .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// `Bruitage-0.10.28.exe`: the name the Release gives, which a download keeps.
fn versioned(name: &str) -> bool {
    name.strip_prefix("Bruitage-")
        .and_then(|n| n.strip_suffix(".exe"))
        .is_some_and(|version| dotted(release_of(version)))
}

/// Where the new exe goes: over the running one, or, when its name holds its version, next to it
/// under the new version, so the name never lies.
fn target(current: &Path, version: &str) -> PathBuf {
    match current.file_name().and_then(|n| n.to_str()) {
        Some(name) if versioned(name) => current.with_file_name(format!("Bruitage-{version}.exe")),
        _ => current.to_path_buf(),
    }
}

/// `Bruitage.exe` -> `Bruitage.exe.old`.
pub(crate) fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// Puts `bytes` at `target`, and returns it. Windows does not let a running exe be overwritten or
/// deleted, but lets it be renamed: the running one steps aside as `.old`, which the new exe
/// removes when it starts. Any failure leaves the running exe where it was.
fn swap(current: &Path, target: &Path, bytes: &[u8]) -> Result<PathBuf, String> {
    let staged = beside(target, ".new");
    write_synced(&staged, bytes).map_err(|e| error("écriture du nouvel exe", e))?;
    put(current, target, &staged)
}

fn error(what: &str, e: std::io::Error) -> String {
    format!("{what} : {e}")
}

/// A rename, tried again a few times when the file is held: an antivirus often keeps a handle on
/// an exe it has just seen written, while it scans it.
pub(crate) fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    const BUSY: [i32; 3] = [5, 32, 33]; // access denied, sharing and lock violations
    let mut attempt = 0;
    loop {
        match fs::rename(from, to) {
            Err(e) if attempt < 8 && e.raw_os_error().is_some_and(|c| BUSY.contains(&c)) => {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            done => return done,
        }
    }
}

/// Moves the `staged` exe to `target`, the running one stepping aside when it is in the way.
fn put(current: &Path, target: &Path, staged: &Path) -> Result<PathBuf, String> {
    let put = if target == current {
        let old = beside(current, ".old");
        let _ = fs::remove_file(&old); // one left by an earlier update
        fs::rename(current, &old)
            .map_err(|e| error("exe en cours", e))
            .and_then(|()| {
                rename(staged, target).map_err(|e| {
                    let _ = fs::rename(&old, current);
                    error("nouvel exe", e)
                })
            })
    } else {
        rename(staged, target).map_err(|e| error("nouvel exe", e))
    };
    if put.is_err() {
        let _ = fs::remove_file(staged);
    }
    put.map(|()| target.to_path_buf())
}

/// How long the new exe is watched after it was put in place.
const SETTLE: Duration = Duration::from_secs(3);

/// An antivirus that dislikes the new exe often removes it a moment after it was written, after
/// the rename has gone through. Watches `target` for `wait`; if it vanished or changed, puts the
/// running exe back (when the new one took its name) rather than closing the window on nothing.
fn confirm(current: &Path, target: &Path, size: usize, wait: Duration) -> Result<(), String> {
    let end = Instant::now() + wait;
    loop {
        if !fs::metadata(target).is_ok_and(|m| m.len() == size as u64) {
            if target == current {
                let _ = fs::remove_file(target);
                let _ = rename(&beside(current, ".old"), current);
            }
            return Err("le nouvel exe a été retiré juste après son écriture (un antivirus ?), la version actuelle reste en place".into());
        }
        if Instant::now() >= end {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Downloads, checks and puts the new exe in place, and arranges its start once this instance
/// has closed. The caller closes the window when this returns Ok; an Err is a sentence for the
/// user. The exe that was running is left alone, so that whatever happens to the new one (an
/// antivirus, a build that does not start), a working Bruitage remains.
pub fn install(release: &Release, stage: &dyn Fn(Stage)) -> Result<(), String> {
    let put = || {
        let asset = release
            .asset
            .as_ref()
            .ok_or("version sans fichier vérifiable")?;
        let current = std::env::current_exe().map_err(|e| e.to_string())?;
        let bytes = asset.fetch(stage)?;
        stage(Stage::Installing);
        let start = swap(&current, &target(&current, &release.version), &bytes)?;
        confirm(&current, &start, bytes.len(), SETTLE)?;
        Ok::<_, String>(start)
    };
    let start = put().map_err(|e| format!("Mise à jour impossible : {e}"))?;
    stage(Stage::Restarting);
    relaunch::into(&start).map_err(|e| {
        format!("Mise à jour installée, mais la relance a échoué ({e}) : rouvre Bruitage.")
    })
}

/// At start: what an update left beside the exe. The `.old` is the exe that was running, which
/// can only go once the new one runs, that is, now.
pub fn clean() {
    if let Ok(exe) = std::env::current_exe() {
        clean_beside(&exe);
    }
}

fn clean_beside(exe: &Path) {
    for suffix in [".old", ".new"] {
        let _ = fs::remove_file(beside(exe, suffix));
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    use super::*;

    const DIGEST: &str = "sha256:c7ff5c5a1bda5b6fd20564228534f44fe5e3feeb6366fd76765e8aa699a483c9";

    fn api(tag: &str, assets: Value) -> Value {
        serde_json::json!({ "tag_name": tag, "assets": assets })
    }

    fn exe_asset(name: &str, url: &str, size: u64, digest: &str) -> Value {
        serde_json::json!({ "name": name, "browser_download_url": url, "size": size, "digest": digest })
    }

    fn url(name: &str) -> String {
        format!("{ASSETS}v0.10.29/{name}")
    }

    #[test]
    fn the_release_names_its_exe_with_what_is_needed_to_check_it() {
        let name = "Bruitage-0.10.29.exe";
        let json = api(
            "v0.10.29",
            serde_json::json!([
                exe_asset(
                    "bruitage-server-linux-x86_64",
                    &url("bruitage-server-linux-x86_64"),
                    9,
                    "sha256:00"
                ),
                exe_asset(name, &url(name), 15_014_912, DIGEST),
            ]),
        );
        let release = Release::from_api(&json).unwrap();
        assert_eq!(release.version, "0.10.29");
        let asset = release.asset.unwrap();
        assert_eq!(
            (asset.url.as_str(), asset.size),
            (url(name).as_str(), 15_014_912)
        );
        assert_eq!(asset.sha256, DIGEST[7..].to_ascii_uppercase());
    }

    #[test]
    fn a_release_that_cannot_be_checked_is_only_offered_as_a_page() {
        let name = "Bruitage-0.10.29.exe";
        let cases = [
            // No digest (an older release), a short one, another algorithm.
            exe_asset(name, &url(name), 100, ""),
            exe_asset(name, &url(name), 100, "sha256:abcd"),
            exe_asset(name, &url(name), 100, &DIGEST.replace("sha256", "sha1")),
            // Not from this project's Releases, or over plain http.
            exe_asset(
                name,
                "https://example.com/Bruitage-0.10.29.exe",
                100,
                DIGEST,
            ),
            exe_asset(name, &url(name).replace("https", "http"), 100, DIGEST),
            // Empty, or absurdly big.
            exe_asset(name, &url(name), 0, DIGEST),
            exe_asset(name, &url(name), 10_000_000_000, DIGEST),
            // Not the exe of this very version.
            exe_asset(
                "Bruitage-0.10.28.exe",
                &url("Bruitage-0.10.28.exe"),
                100,
                DIGEST,
            ),
        ];
        for asset in cases {
            let release = Release::from_api(&api("v0.10.29", serde_json::json!([asset]))).unwrap();
            assert_eq!(release.asset, None, "{release:?}");
        }
        assert_eq!(Release::from_api(&serde_json::json!({})), None);
    }

    #[test]
    fn a_tag_that_is_not_a_version_is_no_release() {
        let asset = |v: &str| {
            let name = format!("Bruitage-{v}.exe");
            exe_asset(&name, &url(&name), 100, DIGEST)
        };
        for tag in [
            "",
            "v",
            "vv0.10.29",
            "0..1",
            "0.10.",
            "0.10.29-beta",
            "+0.10",
            "0.10.29/../x",
            r"0.10.29\..\x",
            "0.10.29 ",
            "٣.1",
        ] {
            let json = api(tag, serde_json::json!([asset(tag.trim_start_matches('v'))]));
            assert_eq!(Release::from_api(&json), None, "{tag:?}");
        }
        for (tag, version) in [("v0.10.29", "0.10.29"), ("0.10.29", "0.10.29"), ("v1", "1")] {
            let release = Release::from_api(&api(tag, serde_json::json!([]))).unwrap();
            assert_eq!(release.version, version);
        }
    }

    #[test]
    fn only_the_file_the_release_describes_is_accepted() {
        let bytes = b"MZ a program, more or less";
        let asset = |size: usize, sha: String| Asset {
            url: String::new(),
            size,
            sha256: sha,
        };
        let good = sha256(bytes);
        assert!(asset(bytes.len(), good.clone()).verify(bytes).is_ok());
        // One byte changed: the size is the same, the sum is not.
        let mut altered = bytes.to_vec();
        altered[10] ^= 1;
        assert!(asset(bytes.len(), good.clone()).verify(&altered).is_err());
        // Truncated, or a page of an error instead of a program, even with the right sum.
        assert!(asset(bytes.len() + 1, good).verify(bytes).is_err());
        let page = b"<html>404</html>";
        assert!(asset(page.len(), sha256(page)).verify(page).is_err());
    }

    /// Against the real GitHub: the latest Release is described by its digest, and the exe that
    /// downloads matches it. 15 MB, hence ignored by default:
    /// `cargo test the_published_exe -- --ignored`.
    #[test]
    #[ignore = "downloads the latest release"]
    fn the_published_exe_downloads_and_matches_its_digest() {
        let release = latest().unwrap();
        let asset = release
            .asset
            .expect("the latest release has a checkable exe");
        let bytes = asset.fetch(&|_| {}).unwrap();
        assert_eq!(bytes.len(), asset.size);
        // And the check really bites: one byte off is refused.
        let mut altered = bytes;
        altered[100] ^= 1;
        assert!(asset.verify(&altered).is_err());
    }

    #[test]
    fn the_new_exe_keeps_a_name_that_tells_its_version() {
        let at = |name: &str| Path::new(r"C:\Users\me\Downloads").join(name);
        // A download keeps the name of the Release: the new one sits next to it, renamed.
        assert_eq!(
            target(&at("Bruitage-0.10.28.exe"), "0.10.29"),
            at("Bruitage-0.10.29.exe")
        );
        assert_eq!(
            target(&at("Bruitage-0.10.29-beta.1.exe"), "0.10.29"),
            at("Bruitage-0.10.29.exe")
        );
        // An installed or renamed exe has a name of its own: replaced where it is.
        for name in [
            "Bruitage.exe",
            "mon son.exe",
            "Bruitage-beta.exe",
            "Bruitage-.exe",
            "Bruitage-1..2.exe",
        ] {
            assert_eq!(target(&at(name), "0.10.29"), at(name), "{name}");
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("bruitage-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_stopped_exe_is_replaced_and_the_old_one_kept_for_the_new_one_to_remove() {
        let dir = scratch("stopped");
        let current = dir.join("Bruitage.exe");
        fs::write(&current, b"MZ old").unwrap();
        assert_eq!(swap(&current, &current, b"MZ new").unwrap(), current);
        assert_eq!(fs::read(&current).unwrap(), b"MZ new");
        assert_eq!(fs::read(beside(&current, ".old")).unwrap(), b"MZ old");
        assert!(!beside(&current, ".new").exists());
        // A second update finds the first one's leftover and goes on.
        swap(&current, &current, b"MZ newer").unwrap();
        assert_eq!(fs::read(&current).unwrap(), b"MZ newer");
        assert_eq!(fs::read(beside(&current, ".old")).unwrap(), b"MZ new");
        // The new exe, at its start, clears what is left beside it and only that.
        clean_beside(&current);
        assert!(!beside(&current, ".old").exists());
        assert_eq!(fs::read(&current).unwrap(), b"MZ newer");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_versioned_exe_gets_its_successor_beside_it_and_keeps_itself() {
        let dir = scratch("versioned");
        let current = dir.join("Bruitage-0.10.28.exe");
        fs::write(&current, b"MZ old").unwrap();
        let new = target(&current, "0.10.29");
        let start = swap(&current, &new, b"MZ new").unwrap();
        assert_eq!(start, dir.join("Bruitage-0.10.29.exe"));
        assert_eq!(fs::read(&start).unwrap(), b"MZ new");
        // The running one is untouched: nothing deletes it, so a failing new one costs nothing.
        assert_eq!(fs::read(&current).unwrap(), b"MZ old");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failure_leaves_the_running_exe_where_it_was() {
        let dir = scratch("failure");
        let current = dir.join("Bruitage.exe");
        fs::write(&current, b"MZ old").unwrap();
        // Nowhere to write the new one: a folder holds the name it would take.
        fs::create_dir(beside(&current, ".new")).unwrap();
        assert!(swap(&current, &current, b"MZ new").is_err());
        assert_eq!(fs::read(&current).unwrap(), b"MZ old");
        assert!(!beside(&current, ".old").exists());
        // The new one lost after the old one stepped aside: the old one comes back.
        let lost = dir.join("never written.new");
        assert!(put(&current, &current, &lost).is_err());
        assert_eq!(fs::read(&current).unwrap(), b"MZ old");
        assert!(!beside(&current, ".old").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_exe_removed_by_an_antivirus_brings_the_old_one_back() {
        let wait = Duration::from_millis(300);
        let dir = scratch("removed");
        let current = dir.join("Bruitage.exe");
        fs::write(&current, b"MZ old").unwrap();
        swap(&current, &current, b"MZ new").unwrap();
        // Still there, whole: the update stands, and the old exe waits for the new one to clear it.
        confirm(&current, &current, 6, wait).unwrap();
        assert_eq!(fs::read(&current).unwrap(), b"MZ new");
        assert_eq!(fs::read(beside(&current, ".old")).unwrap(), b"MZ old");
        // Gone a moment later, as an antivirus does: the old one is put back under its name.
        fs::remove_file(&current).unwrap();
        assert!(confirm(&current, &current, 6, wait).is_err());
        assert_eq!(fs::read(&current).unwrap(), b"MZ old");
        assert!(!beside(&current, ".old").exists());
        // Emptied rather than removed (a quarantine can leave a stub): same.
        swap(&current, &current, b"MZ new").unwrap();
        fs::write(&current, b"").unwrap();
        assert!(confirm(&current, &current, 6, wait).is_err());
        assert_eq!(fs::read(&current).unwrap(), b"MZ old");
        let _ = fs::remove_dir_all(&dir);

        // A versioned exe keeps itself: nothing to put back, only the refusal.
        let dir = scratch("removed-versioned");
        let current = dir.join("Bruitage-0.10.28.exe");
        fs::write(&current, b"MZ old").unwrap();
        let new = target(&current, "0.10.29");
        swap(&current, &new, b"MZ new").unwrap();
        fs::remove_file(&new).unwrap();
        assert!(confirm(&current, &new, 6, wait).is_err());
        assert_eq!(fs::read(&current).unwrap(), b"MZ old");
        let _ = fs::remove_dir_all(&dir);
    }

    /// The whole point of the `.old`: Windows lets a running exe be renamed but not removed.
    #[test]
    fn a_running_exe_can_step_aside_and_goes_when_it_exits() {
        let dir = scratch("running");
        let current = dir.join("Bruitage.exe");
        // A copy of cmd.exe, held running by a child that waits for a while.
        fs::copy(r"C:\Windows\System32\cmd.exe", &current).unwrap();
        let mut running = Command::new(&current)
            .args(["/c", "ping -n 30 127.0.0.1 >nul"])
            .creation_flags(crate::winutil::CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        swap(&current, &current, b"MZ new").unwrap();
        assert_eq!(fs::read(&current).unwrap(), b"MZ new");
        let old = beside(&current, ".old");
        assert!(fs::remove_file(&old).is_err(), "removable while it runs");
        running.kill().unwrap();
        running.wait().unwrap();
        fs::remove_file(&old).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
