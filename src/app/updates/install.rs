use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};

const MAX_ZIP: u64 = 96 * 1024 * 1024;
const MAX_EXE: u64 = 192 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct Package {
    url: String,
    digest: String,
    size: u64,
    version: Version,
}

fn sha256(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(&mut hex, "{byte:02x}").unwrap();
    }
    hex
}

impl Package {
    pub(super) fn new(asset: &Asset, url: &str, version: &Version) -> Option<Self> {
        let digest = asset.digest.as_deref()?.strip_prefix("sha256:")?;
        if digest.len() != 64
            || !digest.bytes().all(|c| c.is_ascii_hexdigit())
            || !(1..=MAX_ZIP).contains(&asset.size)
        {
            return None;
        }
        Some(Self {
            url: url.into(),
            digest: digest.to_ascii_lowercase(),
            size: asset.size,
            version: version.clone(),
        })
    }

    fn download(&self) -> Result<Vec<u8>, String> {
        let config = ureq::Agent::config_builder()
            .https_only(true)
            .timeout_global(Some(Duration::from_secs(120)))
            .build();
        let bytes = ureq::Agent::new_with_config(config)
            .get(&self.url)
            .header("User-Agent", "GenBrot")
            .call()
            .and_then(|mut response| {
                response
                    .body_mut()
                    .with_config()
                    .limit(self.size)
                    .read_to_vec()
            })
            .map_err(|_| "Download failed. Check your connection and try again.")?;
        self.verify(&bytes)
    }

    fn verify(&self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        if bytes.len() as u64 != self.size || sha256(bytes) != self.digest {
            return Err(
                "The download did not match GitHub’s SHA-256. Nothing was installed.".into(),
            );
        }
        extract(bytes, &self.version)
            .map_err(|_| "The ZIP does not contain a valid GenBrot Windows executable.".into())
    }
}

// Never unpack arbitrary archive paths into the application directory.
fn extract(bytes: &[u8], version: &Version) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut archive = zip::ZipArchive::new(io::Cursor::new(bytes))?;
    let expected = format!("GenBrot-{version}-windows-x64/GenBrot.exe");
    let mut found = None;
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        if entry.name_raw() != expected.as_bytes() {
            continue;
        }
        let size = entry.size();
        if found.is_some()
            || !entry.is_file()
            || entry.is_symlink()
            || !(64..=MAX_EXE).contains(&size)
        {
            return Err("invalid entry".into());
        }
        let mut exe = Vec::new();
        entry.take(size + 1).read_to_end(&mut exe)?;
        if exe.len() as u64 != size || !exe.starts_with(b"MZ") {
            return Err("invalid image".into());
        }
        let pe = u32::from_le_bytes(exe[60..64].try_into()?) as usize;
        if !exe
            .get(pe..)
            .is_some_and(|data| data.starts_with(b"PE\0\0\x64\x86"))
        {
            return Err("expected x64".into());
        }
        found = Some(exe);
    }
    found.ok_or_else(|| "missing executable".into())
}

#[derive(Default)]
pub(super) struct Installer {
    pub(super) original: Option<same_file::Handle>,
    pending: Option<mpsc::Receiver<Result<Vec<u8>, String>>>,
    discard_pending: bool,
    ready: Option<Vec<u8>>,
    pub(super) error: Option<String>,
}

impl Installer {
    pub(super) fn reset(&mut self) {
        // The blocking HTTP call can outlive the dialogue. Keep its slot until
        // completion so reopening cannot stack concurrent package downloads.
        self.discard_pending = self.pending.is_some();
        self.ready = None;
        self.error = None;
    }

    pub(super) fn start(&mut self, package: Package, ctx: egui::Context) {
        if self.pending.is_some() {
            return;
        }
        self.reset();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        if std::thread::Builder::new()
            .name("GenBrot download".into())
            .spawn(move || {
                let _ = tx.send(package.download());
                ctx.request_repaint();
            })
            .is_err()
        {
            self.pending = None;
            self.error = Some("Could not start the download.".into());
        }
    }

    pub(super) fn poll(&mut self) {
        let Some(rx) = &self.pending else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("The download was interrupted.".into()),
        };
        self.pending = None;
        if std::mem::take(&mut self.discard_pending) {
            return;
        }
        match result {
            Ok(bytes) => self.ready = Some(bytes),
            Err(message) => self.error = Some(message),
        }
    }

    pub(super) fn discarding(&self) -> bool {
        self.discard_pending
    }

    pub(super) fn action(&self) -> Action {
        if self.pending.is_some() {
            Action::Waiting
        } else if self.ready.is_some() {
            Action::Install
        } else {
            Action::Download
        }
    }

    pub(super) fn install(&mut self) -> Result<(), String> {
        let original = self
            .original
            .as_ref()
            .ok_or("Could not identify the running executable.")?;
        let path = std::env::current_exe().map_err(|e| e.to_string())?;
        let bytes = self.ready.as_ref().ok_or("Download the update first.")?;
        replace(&path, original, bytes, |path| {
            std::process::Command::new(path).spawn().map(|_| ())
        })
        .map_err(|e| format!("Update failed. {e}"))
    }
}

fn replace(
    path: &Path,
    original: &same_file::Handle,
    bytes: &[u8],
    launch: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("No installation folder."))?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    let staged = staged.into_temp_path();
    let dir = tempfile::Builder::new()
        .prefix(&format!("GenBrot-backup-{CURRENT}-"))
        .tempdir_in(parent)?;
    let backup = dir.path().join("GenBrot.exe");
    let current = same_file::Handle::from_path(path)?;
    if &current != original {
        return Err(io::Error::other("This copy has changed. Reopen GenBrot."));
    }
    // Serialise competing installers for this executable, including other sessions.
    let lock = fs::File::open(path)?;
    lock.try_lock().map_err(io::Error::from)?;
    if same_file::Handle::from_path(path)? != current {
        return Err(io::Error::other("Another instance has updated GenBrot."));
    }
    fs::rename(path, &backup)?;
    // Never let TempDir cleanup remove the rollback copy.
    let folder = dir.keep();
    let result = match staged.persist_noclobber(path) {
        Err(e) => Err(e.error),
        Ok(()) => launch(path).inspect_err(|_| {
            let _ = fs::rename(path, folder.join("failed-update.exe"));
        }),
    };
    if let Err(err) = result {
        if path.try_exists()? || fs::rename(&backup, path).is_err() {
            return Err(io::Error::other(format!(
                "{err}. Previous copy saved at {}",
                backup.display()
            )));
        }
        let _ = fs::remove_dir(folder);
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dismissed_download_holds_its_slot_and_discards_late_results() {
        for result in [Ok(vec![1]), Err(String::from("late failure"))] {
            let (tx, rx) = mpsc::channel();
            let mut updates = Updates::default();
            updates.installer.pending = Some(rx);
            for _ in 0..3 {
                updates.installer.reset();
                assert!(updates.installer.discarding());
                updates.poll();
                assert!(updates.pending.is_none());
                assert!(updates.installer.action() == Action::Waiting);
            }
            tx.send(result).unwrap();
            updates.poll();
            assert!(!updates.installer.discarding());
            assert!(updates.installer.action() == Action::Download);
            assert!(updates.installer.error.is_none());
        }
    }

    #[test]
    fn changed_or_unverified_packages_are_refused() {
        let mut asset = Asset {
            name: "GenBrot.zip".into(),
            state: "uploaded".into(),
            size: 4,
            digest: None,
        };
        let version = Version::new(1, 0, 0);
        assert!(Package::new(&asset, "", &version).is_none());
        asset.digest = Some(format!("sha256:{}", sha256(b"test")));
        let package = Package::new(&asset, "", &version).unwrap();
        assert!(package.verify(b"best").unwrap_err().contains("SHA-256"));
        assert!(package.verify(b"test").unwrap_err().contains("ZIP"));
    }

    #[test]
    fn failure_restores_original_and_preserves_adjacent_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("GenBrot.exe");
        let project = dir.path().join("project.mandelbrot");
        fs::write(&path, b"old").unwrap();
        fs::write(&project, b"user").unwrap();
        let original = same_file::Handle::from_path(&path).unwrap();
        let err = replace(&path, &original, b"new", |p| {
            assert_eq!(fs::read(p)?, b"new");
            Err(io::Error::other("launch failed"))
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "launch failed");
        assert_eq!(fs::read(&path).unwrap(), b"old");
        assert_eq!(fs::read(&project).unwrap(), b"user");
        fs::rename(&path, dir.path().join("old.exe")).unwrap();
        fs::write(&path, b"other").unwrap();
        assert!(replace(&path, &original, b"new", |_| panic!()).is_err());
        assert_eq!(fs::read(path).unwrap(), b"other");
    }

    #[test]
    fn changes_or_active_png_block_restart() {
        let mut studio = Studio::with_context(&egui::Context::default());
        assert!(studio.install_blocker().is_none());
        studio.coordinate_dirty = true;
        assert!(studio.install_blocker().is_some());
        studio.coordinate_dirty = false;
        studio.png_worker = Some(std::thread::spawn(|| Err("test".into())));
        assert!(studio.install_blocker().is_some());
    }

    #[test]
    #[ignore = "downloads the public release without launching it"]
    fn live_download_and_verify() {
        let update = fetch(&Version::parse("0.6.0-preview.8").unwrap())
            .unwrap()
            .unwrap();
        let package = update.package.unwrap();
        let bytes = package.download().unwrap();
        println!(
            "Verified {}. Extracted executable SHA-256 {}",
            package.version,
            sha256(&bytes)
        );
    }

    #[test]
    #[ignore = "runs an isolated copy of the Rust test binary"]
    fn replace_running_copy() {
        let exe = std::env::current_exe().unwrap();
        if std::env::var_os("GENBROT_TEST_COPY").as_deref() == Some(exe.as_os_str())
            && exe.file_name().unwrap() == "GenBrot-test-copy.exe"
        {
            let original = same_file::Handle::from_path(&exe).unwrap();
            let bytes = fs::read(&exe).unwrap();
            replace(&exe, &original, &bytes, |p| {
                let child = std::process::Command::new(p).arg("--list").output()?;
                assert!(child.status.success());
                Ok(())
            })
            .unwrap();
            assert_ne!(same_file::Handle::from_path(&exe).unwrap(), original);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("GenBrot-test-copy.exe");
        fs::copy(exe, &copy).unwrap();
        let output = std::process::Command::new(&copy)
            .env("GENBROT_TEST_COPY", &copy)
            .args(["--ignored", "replace_running_copy", "--nocapture"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            fs::read_dir(dir.path())
                .unwrap()
                .flatten()
                .any(|item| item.path().join("GenBrot.exe").is_file())
        );
    }
}
