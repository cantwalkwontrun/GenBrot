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
    check_mp4_header(source)?;
    let path = publication_path(path)?;
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing folder")?)
        .map_err(|e| e.to_string())?;
    let mut file = std::fs::File::open(source).map_err(|e| e.to_string())?;
    std::io::copy(&mut file, &mut tmp).map_err(|e| e.to_string())?;
    tmp.as_file().sync_all().map_err(|e| e.to_string())?;
    check_mp4_header(tmp.path())?;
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
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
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
    if control.is_cancelled() {
        return Err("Copy cancelled.".into());
    }
    tmp.persist_noclobber(path).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
