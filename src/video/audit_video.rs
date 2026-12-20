#[cfg(test)]
mod p6audit_video {
    use super::*;
    fn request(dir: &Path) -> VideoRequest {
        VideoRequest {
            options: VideoOptions {
                width: 64,
                height: 64,
                fps: 4,
                seconds: 1.,
                iterations: 32,
                output: dir.join("short.mp4").to_string_lossy().into_owned(),
                ..Default::default()
            },
            backend: Backend::Cpu,
            start: View::default(),
            end: View::default(),
            formula: None,
            colours: ColourSettings::default(),
            tracks: Tracks::default(),
        }
    }
    #[test]
    #[ignore = "requires FFmpeg"]
    fn recovery_with_only_one_byte_of_media() {
        let dir = tempfile::tempdir().unwrap();
        let q = request(dir.path());
        let path = export(&q, None, Arc::new(VideoControl::new()), |_| {}).unwrap();
        let mut data = std::fs::read(&path).unwrap();
        let mut offset = 0;
        while &data[offset + 4..offset + 8] != b"mdat" {
            offset += u32::from_be_bytes(data[offset..offset + 4].try_into().unwrap()) as usize;
        }
        data.truncate(offset + 9);
        // ISO BMFF accepts a zero box size to indicate "up to EOF".
        data[offset..offset + 4].copy_from_slice(&0u32.to_be_bytes());
        let damaged = dir.path().join("short-media.mp4");
        std::fs::write(&damaged, &data).unwrap();
        let decode = |p: &Path| {
            let mut cmd = Command::new(q.options.ffmpeg.trim());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            cmd.args([
                "-hide_banner",
                "-nostdin",
                "-loglevel",
                "error",
                "-xerror",
                "-i",
            ])
            .arg(p)
            .args(["-f", "null", "-"])
            .output()
            .unwrap()
        };
        assert!(decode(&path).status.success());
        let bad = decode(&damaged);
        assert!(!bad.status.success());
        eprintln!(
            "Damaged fixture {} bytes, FFmpeg decode {}",
            data.len(),
            String::from_utf8_lossy(&bad.stderr)
        );
        assert!(
            save_recovered(&damaged, &dir.path().join("copy.mp4")).is_err(),
            "Recovery accepts an undecodable file when mdat runs to EOF"
        );
    }
    #[test]
    fn compatible_repeat_incompatible_camera_checkpoint() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = request(dir.path());
        q.options.checkpoints = true;
        let pixels = vec![42; 64 * 64 * 4];
        let store = checkpoint::Checkpoints::open(&q).unwrap();
        store.write(0, &pixels).unwrap();
        assert_eq!(store.read(0).unwrap(), pixels);
        assert!(checkpoint::Checkpoints::inspect(&q).is_err());
        drop(store);
        q.options.repeat_count = 3;
        assert_eq!(checkpoint::Checkpoints::inspect(&q), Ok(true));
        q.colours.camera.axes[0] = 12.;
        assert!(checkpoint::Checkpoints::inspect(&q).is_err());
    }
}
