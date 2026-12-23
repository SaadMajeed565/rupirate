mod common;

use std::time::Duration;

use rupirate_ffmpeg::{
    AudioCodec, Container, Ffmpeg, FfmpegError, FfmpegSettings, MediaInput, Preset, VideoCodec,
};

#[test]
fn missing_binary_is_named_honestly() {
    let ffmpeg = Ffmpeg::from_settings(
        FfmpegSettings::new().ffmpeg_binary("rupirate-no-such-ffmpeg-binary"),
    )
    .unwrap();
    match ffmpeg.version() {
        Err(FfmpegError::BinaryNotFound { binary }) => {
            assert_eq!(binary, "rupirate-no-such-ffmpeg-binary");
        }
        other => panic!("expected BinaryNotFound, got {other:?}"),
    }
}

#[test]
fn flag_like_input_name_is_a_file_not_a_flag() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("flaglike");
    let input = common::generate_video(&dir, 1);
    // A file whose name looks like an FFmpeg flag, in a directory
    // the job runs against by relative-looking name.
    let tricky = dir.join("-protocol_whitelist.mp4");
    std::fs::copy(&input, &tricky).unwrap();
    let probe = Ffmpeg::new().probe(&tricky).unwrap();
    assert!(probe.has_video());
}

#[test]
fn output_symlink_and_traversal_are_refused() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("symlink");
    let input = common::generate_video(&dir, 1);
    let victim = dir.join("victim.txt");
    std::fs::write(&victim, "do not overwrite").unwrap();
    let link = dir.join("out.mp4");
    std::os::unix::fs::symlink(&victim, &link).unwrap();

    let error = Ffmpeg::new()
        .transcoder(&input, &link)
        .overwrite(true)
        .run()
        .unwrap_err();
    assert!(matches!(error, FfmpegError::InvalidOutput(_)), "{error:?}");
    assert_eq!(
        std::fs::read_to_string(&victim).unwrap(),
        "do not overwrite"
    );

    // Traversal in the output name resolves inside the chosen
    // directory's parent chain only as far as the caller wrote it;
    // the file name itself can never add segments.
    let escaped = dir.join("sub").join("..").join("escaped.mp4");
    std::fs::create_dir(dir.join("sub")).unwrap();
    let outcome = Ffmpeg::new().transcoder(&input, &escaped).run().unwrap();
    assert_eq!(outcome.output.path, dir.join("escaped.mp4"));
}

#[test]
fn output_equal_to_input_and_existing_output_are_refused() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("samefile");
    let input = common::generate_video(&dir, 1);
    let error = Ffmpeg::new()
        .transcoder(&input, &input)
        .overwrite(true)
        .run()
        .unwrap_err();
    assert!(matches!(error, FfmpegError::InvalidOutput(_)), "{error:?}");

    let output = dir.join("out.mp4");
    Ffmpeg::new().transcoder(&input, &output).run().unwrap();
    let error = Ffmpeg::new().transcoder(&input, &output).run().unwrap_err();
    assert!(matches!(error, FfmpegError::InvalidOutput(_)), "{error:?}");
    // And with overwrite it succeeds.
    Ffmpeg::new()
        .transcoder(&input, &output)
        .overwrite(true)
        .run()
        .unwrap();
}

#[test]
fn remote_inputs_are_off_by_default_and_policed_when_on() {
    let dir = common::temp_dir("remote");
    let output = dir.join("out.mp4");
    let error = Ffmpeg::new()
        .transcoder(
            MediaInput::remote("https://cdn.example.com/video.mp4"),
            &output,
        )
        .args()
        .unwrap_err();
    assert!(matches!(error, FfmpegError::InvalidInput(_)), "{error:?}");

    let allowing = Ffmpeg::from_settings(FfmpegSettings::new().allow_remote_inputs(true)).unwrap();
    for refused in [
        "http://cdn.example.com/video.mp4",
        "https://169.254.169.254/latest/meta-data",
        "https://localhost/video.mp4",
        "https://user:pass@cdn.example.com/video.mp4",
    ] {
        let error = allowing
            .transcoder(MediaInput::remote(refused), &output)
            .args()
            .unwrap_err();
        assert!(
            matches!(error, FfmpegError::InvalidInput(_)),
            "{refused}: {error:?}"
        );
        assert!(!error.to_string().contains("pass"), "{error}");
    }
    // A public https URL builds, with the widened whitelist only.
    let args = allowing
        .transcoder(
            MediaInput::remote("https://cdn.example.com/video.mp4?sig=secret"),
            &output,
        )
        .args()
        .unwrap();
    assert!(args
        .join(" ")
        .contains("-protocol_whitelist https,tls,tcp,crypto"));
}

#[test]
fn extra_args_cannot_undo_the_guarantees() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("extra");
    let input = common::generate_video(&dir, 1);
    for refused in [
        vec!["-i".to_string(), "/etc/passwd".to_string()],
        vec!["-protocol_whitelist".to_string(), "file,http".to_string()],
        vec!["-y".to_string()],
        vec!["-filter_complex_script".to_string(), "/tmp/x".to_string()],
        vec!["-lavfi".to_string(), "movie=/etc/passwd".to_string()],
        vec!["https://evil.example.com/x".to_string()],
        vec!["-f".to_string(), "mp4".to_string()],
        // A bare path is a second output file to FFmpeg.
        vec!["/tmp/second-output.mp4".to_string()],
        vec!["-vf".to_string(), "movie=/etc/passwd".to_string()],
        vec!["-attach".to_string(), "secret.txt".to_string()],
    ] {
        let error = Ffmpeg::new()
            .transcoder(&input, dir.join("out.mp4"))
            .extra_args(refused.clone())
            .args()
            .unwrap_err();
        assert!(
            matches!(error, FfmpegError::Configuration(_)),
            "{refused:?}: {error:?}"
        );
    }
}

#[test]
fn codec_container_mismatches_and_bad_numbers_fail_fast() {
    let dir = common::temp_dir("mismatch");
    let input = dir.join("input.mp4");
    std::fs::write(&input, b"not media").unwrap();
    let cases = [
        Ffmpeg::new()
            .transcoder(&input, dir.join("out.webm"))
            .container(Container::WebM)
            .video_codec(VideoCodec::H264)
            .audio_codec(AudioCodec::Opus)
            .args(),
        Ffmpeg::new()
            .transcoder(&input, dir.join("out.mp3"))
            .container(Container::Mp3)
            .audio_codec(AudioCodec::Mp3)
            .args(),
        Ffmpeg::new()
            .transcoder(&input, dir.join("out.mp4"))
            .resize(641, 480)
            .args(),
        Ffmpeg::new()
            .transcoder(&input, dir.join("out.mp4"))
            .resize(16384, 16384)
            .args(),
        Ffmpeg::new()
            .transcoder(&input, dir.join("out.mp4"))
            .crf(99)
            .args(),
        Ffmpeg::new()
            .transcoder(&input, dir.join("out.mp4"))
            .fps(f64::NAN)
            .args(),
        Ffmpeg::new()
            .transcoder(&input, dir.join("out.mp4"))
            .metadata("title", "bad\nvalue")
            .args(),
        Ffmpeg::new().transcoder(&input, dir.join("out.png")).args(),
    ];
    for result in cases {
        assert!(result.is_err(), "expected refusal, got {result:?}");
    }
}

#[test]
fn output_cap_kills_the_job_and_removes_partial() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("cap");
    let input = common::generate_video(&dir, 2);
    let output = dir.join("out.mp4");
    let ffmpeg = Ffmpeg::from_settings(FfmpegSettings::new().max_output_bytes(2048)).unwrap();
    let error = ffmpeg.transcoder(&input, &output).run().unwrap_err();
    assert!(
        matches!(error, FfmpegError::OutputTooLarge { .. }),
        "{error:?}"
    );
    assert!(!output.exists(), "partial output was left behind");
}

#[test]
fn timeout_kills_the_job_and_removes_partial() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("timeout");
    let input = common::generate_video(&dir, 30);
    let output = dir.join("out.mp4");
    let ffmpeg =
        Ffmpeg::from_settings(FfmpegSettings::new().timeout(Duration::from_secs(1))).unwrap();
    let error = ffmpeg
        .transcoder(&input, &output)
        .resize(1920, 1440)
        .fps(30.0)
        .crf(18)
        .preset(Preset::Veryslow)
        .run()
        .unwrap_err();
    assert!(matches!(error, FfmpegError::Timeout { .. }), "{error:?}");
    assert!(!output.exists(), "partial output was left behind");
}

#[test]
fn thumbnail_pattern_attacks_are_refused() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("pattern");
    let input = common::generate_video(&dir, 1);
    for pattern in [
        dir.join("frame.jpg"),
        dir.join("frame-%d.jpg"),
        dir.join("frame-%04d-%02d.jpg"),
        dir.join("%04d").join("frame.jpg"),
        dir.join("frame-%99d.jpg"),
    ] {
        let result = Ffmpeg::new()
            .thumbnails(&input)
            .sequence(1.0, pattern.clone(), 5);
        assert!(result.is_err(), "accepted pattern {pattern:?}");
    }
}

#[test]
fn probe_of_a_non_media_file_fails_cleanly() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("notmedia");
    let fake = dir.join("fake.mp4");
    std::fs::write(&fake, b"this is not a video at all").unwrap();
    let error = Ffmpeg::new().probe(&fake).unwrap_err();
    assert!(matches!(error, FfmpegError::Failed { .. }), "{error:?}");
}
