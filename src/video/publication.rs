use super::*;

// MoveFileExW (used by tempfile) requires extended paths for long names.
pub(crate) fn publication_path(path: &Path) -> Result<PathBuf, String> {
    validate_name(path)?;
    #[cfg(windows)]
    {
        let absolute = std::path::absolute(path).map_err(|e| e.to_string())?;
        if absolute.as_os_str().len() >= 240 {
            let parent = absolute
                .parent()
                .ok_or("Missing output folder")?
                .canonicalize()
                .map_err(|e| e.to_string())?;
            return Ok(parent.join(absolute.file_name().ok_or("Missing output filename")?));
        }
    }
    Ok(path.to_owned())
}
pub(super) fn validate_name(path: &Path) -> Result<(), String> {
    if cfg!(windows) {
        if std::path::absolute(path)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .encode_utf16()
            .count()
            > 32600
        {
            return Err("Output path too long for temporary or checkpoint files.".into());
        }
        for component in path.components() {
            if let std::path::Component::Normal(part) = component {
                let name = part.to_string_lossy();
                let base = name
                    .split('.')
                    .next()
                    .unwrap_or_default()
                    .trim_end()
                    .to_ascii_uppercase();
                let serial = base
                    .strip_prefix("COM")
                    .or_else(|| base.strip_prefix("LPT"));
                if matches!(
                    base.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                ) || serial.is_some_and(|s| s.chars().count() == 1 && "123456789¹²³".contains(s))
                    || name.encode_utf16().count() > 255
                    || name.ends_with([' ', '.'])
                    || name.chars().any(|c| c < ' ' || r#"<>:"|?*"#.contains(c))
                {
                    return Err(format!(
                        "Invalid Windows output name ‘{name}’. Choose another filename or folder."
                    ));
                }
            }
        }
    }
    Ok(())
}

// Once encoding and verification succeed the movie belongs to the user,
// including when a competing file appears after preflight.
pub(super) fn publish(
    temp: tempfile::TempPath,
    output: PathBuf,
    control: &VideoControl,
) -> Result<PathBuf, String> {
    let dest = publication_path(&output).unwrap_or_else(|_| output.clone());
    match temp.persist_noclobber(&dest) {
        Ok(()) => Ok(output),
        Err(mut e) => {
            e.path.disable_cleanup(true);
            let path = e.path.to_path_buf();
            *control.recovered.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.clone());
            Err(format!(
                "Could not publish the finished MP4 ({}). Saved recovery copy at {}",
                e.error,
                path.display()
            ))
        }
    }
}

#[cfg(test)]
pub fn save_recovered(source: &Path, path: &Path) -> Result<(), String> {
    recover_copy(source, path, Some("ffmpeg"), &VideoControl::new())
}
fn check_copy(control: &VideoControl) -> Result<(), String> {
    if control.is_cancelled() {
        return Err("Copy cancelled.".into());
    }
    Ok(())
}

fn copy_movie(
    mut source: impl std::io::Read,
    mut target: impl std::io::Write,
    control: &VideoControl,
) -> Result<(), String> {
    let mut buffer = vec![0; 256 * 1024];
    loop {
        check_copy(control)?;
        let n = match source.read(&mut buffer) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            result => result.map_err(|e| e.to_string())?,
        };
        check_copy(control)?;
        if n == 0 {
            return Ok(());
        }
        target.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
    }
}

pub fn recover_copy(
    source: &Path,
    path: &Path,
    decoder: Option<&str>,
    control: &VideoControl,
) -> Result<(), String> {
    validate_output_name(path.to_str().ok_or("Invalid output path")?)?;
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err("Choose an unused filename.".into());
    }
    check_copy(control)?;
    check_mp4_header(source)?;
    let path = publication_path(path)?;
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing folder")?)
        .map_err(|e| e.to_string())?;
    let file = std::fs::File::open(source).map_err(|e| e.to_string())?;
    copy_movie(file, &mut tmp, control)?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    check_mp4_header(tmp.path())?;
    check_copy(control)?;
    if let Some(ffmpeg) = decoder {
        let mut cmd = Command::new(ffmpeg.trim());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd
            .args([
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-abort_on",
                "empty_output",
                "-i",
            ])
            .arg(tmp.path())
            .args(["-map", "0:v:0", "-f", "null", "-"])
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("Cannot start FFmpeg to verify video. {e}"))?;
        loop {
            if control.is_cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Verification cancelled.".into());
            }
            if let Some(status) = child.try_wait().map_err(|error| {
                let _ = child.kill();
                let _ = child.wait();
                error.to_string()
            })? {
                if !status.success() {
                    return Err(
                        "FFmpeg could not decode the complete video track. Original retained."
                            .into(),
                    );
                }
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    }
    check_copy(control)?;
    tmp.persist_noclobber(path).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelled_recovery_never_opens_source_or_publishes() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("movie.mp4");
        let control = VideoControl::new();
        control.cancel();
        let result = recover_copy(&dir.path().join("missing.mp4"), &target, None, &control);
        assert_eq!(result.unwrap_err(), "Copy cancelled.");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn cancellation_during_read_discards_the_pending_chunk() {
        struct Reader<'a>(&'a VideoControl, u8);
        impl std::io::Read for Reader<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.1 += 1;
                if self.1 == 2 {
                    self.0.cancel();
                }
                buf[0] = self.1;
                Ok(1)
            }
        }
        let control = VideoControl::new();
        let mut output = Vec::new();
        let result = copy_movie(Reader(&control, 0), &mut output, &control);
        assert_eq!(result.unwrap_err(), "Copy cancelled.");
        assert_eq!(output, [1]);
    }

    #[test]
    #[cfg(windows)]
    fn invalid_windows_names_are_refused() {
        for name in [
            "bad?.mp4",
            "*.mp4",
            "CON.mp4",
            "Nul.other.mp4",
            "clip:abc.mp4",
            "Com1.mp4",
        ] {
            assert!(validate_output_name(name).is_err(), "{name}");
        }
        assert!(validate_output_name(r"C:\Clips\été 01.mp4").is_ok());
    }
    #[test]
    fn collision_keeps_both_files() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("movie.mp4");
        let mut temp = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        temp.write_all(b"render").unwrap();
        std::fs::write(&target, b"existing").unwrap();
        let ctl = VideoControl::new();
        assert!(publish(temp.into_temp_path(), target.clone(), &ctl).is_err());
        assert_eq!(std::fs::read(target).unwrap(), b"existing");
        assert_eq!(
            std::fs::read(ctl.recovered.into_inner().unwrap().unwrap()).unwrap(),
            b"render"
        );
    }
}
