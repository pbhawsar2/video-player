use std::process::Command;

/// Exercise the installed GStreamer plugins, GTK sink, and GApplication open path together.
#[test]
#[ignore = "requires a graphical session, ffmpeg + libx264 and GStreamer H.264 playback"]
fn bad_media_then_eos_advances_to_a_rendered_video() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::write(dir.join("broken.mp4"), b"not a movie").unwrap();
    for (name, input) in [
        ("first.mp4", "testsrc2=size=320x180:duration=1"),
        ("next #2.mp4", "testsrc2=size=480x270:duration=6"),
    ] {
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    input,
                    "-c:v",
                    "libx264",
                    "-preset",
                    "ultrafast"
                ])
                .arg(dir.join(name))
                .status()
                .unwrap()
                .success()
        );
    }
    let output = Command::new(env!("CARGO_BIN_EXE_video-player"))
        .current_dir(dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("GSETTINGS_BACKEND", "memory")
        .env("VIDEO_PLAYER_TEST_SILENT", "1")
        .args([
            "--auto-quit-secs",
            "4",
            "broken.mp4",
            "first.mp4",
            "next #2.mp4",
        ])
        .output()
        .unwrap();
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{log}");
    assert_eq!(log.matches("Playback error").count(), 1, "{log}");
    assert!(log.contains("next #2.mp4 — Videos"), "{log}");
    assert!(log.contains("480x270"), "{log}");
    let rendered = log
        .split_once("rendered: ")
        .and_then(|(_, tail)| tail.split(',').next()?.parse::<u64>().ok());
    assert!(rendered.is_some_and(|n| n > 0), "{log}");
}
