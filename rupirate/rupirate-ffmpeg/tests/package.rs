mod common;

use std::sync::{Arc, Mutex};

use rupirate_ffmpeg::{
    AudioCodec, Container, Ffmpeg, HlsVariant, ImageFormat, Preset, StreamKind, VideoCodec,
};

#[test]
fn version_reports_the_real_binary() {
    if !common::binaries_available() {
        return;
    }
    let version = Ffmpeg::new().version().unwrap();
    assert!(version.contains("ffmpeg version"), "got: {version}");
}

#[test]
fn probe_reads_a_real_video() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("probe");
    let input = common::generate_video(&dir, 2);
    let probe = Ffmpeg::new().probe(&input).unwrap();
    assert!(probe.has_video());
    assert!(probe.has_audio());
    let video = probe.video_stream().unwrap();
    assert_eq!(video.kind, StreamKind::Video);
    assert_eq!(video.codec, "h264");
    assert_eq!(video.width, Some(320));
    assert_eq!(video.height, Some(240));
    let duration = probe.duration_seconds().unwrap();
    assert!((1.5..=2.5).contains(&duration), "duration {duration}");
}

#[test]
fn transcode_resizes_and_reports_progress() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("transcode");
    let input = common::generate_video(&dir, 2);
    let output = dir.join("small.mp4");
    let updates = Arc::new(Mutex::new(Vec::new()));
    let sink = updates.clone();
    let outcome = Ffmpeg::new()
        .transcoder(&input, &output)
        .fit_height(120)
        .crf(28)
        .preset(Preset::Veryfast)
        .metadata("title", "Small rendition")
        .on_progress(move |progress| sink.lock().unwrap().push(progress))
        .run()
        .unwrap();
    assert!(outcome.output.bytes > 0);
    let probe = Ffmpeg::new().probe(&output).unwrap();
    assert_eq!(probe.video_stream().unwrap().height, Some(120));
    assert_eq!(
        probe.format.tags.get("title").map(String::as_str),
        Some("Small rendition")
    );
    let updates = updates.lock().unwrap();
    assert!(!updates.is_empty(), "no progress updates arrived");
    assert!(updates.last().unwrap().finished);
}

#[test]
fn transcode_extracts_audio_and_trims() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("audio");
    let input = common::generate_video(&dir, 3);
    let output = dir.join("clip.mp3");
    Ffmpeg::new()
        .transcoder(&input, &output)
        .container(Container::Mp3)
        .video_codec(VideoCodec::None)
        .audio_codec(AudioCodec::Mp3)
        .audio_bitrate_kbps(96)
        .start_at(1.0)
        .duration(1.0)
        .run()
        .unwrap();
    let probe = Ffmpeg::new().probe(&output).unwrap();
    assert!(!probe.has_video());
    assert!(probe.has_audio());
    let duration = probe.duration_seconds().unwrap();
    assert!(duration < 1.6, "duration {duration}");
}

#[test]
fn webm_vp9_opus_round_trip() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("webm");
    let input = common::generate_video(&dir, 1);
    let output = dir.join("clip.webm");
    Ffmpeg::new()
        .transcoder(&input, &output)
        .container(Container::WebM)
        .video_codec(VideoCodec::Vp9)
        .audio_codec(AudioCodec::Opus)
        .crf(40)
        .run()
        .unwrap();
    let probe = Ffmpeg::new().probe(&output).unwrap();
    assert_eq!(probe.video_stream().unwrap().codec, "vp9");
    assert_eq!(probe.audio_stream().unwrap().codec, "opus");
}

#[test]
fn thumbnails_capture_and_sequence() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("thumbs");
    let input = common::generate_video(&dir, 3);
    let ffmpeg = Ffmpeg::new();

    let still = dir.join("still.jpg");
    let captured = ffmpeg
        .thumbnails(&input)
        .width(160)
        .format(ImageFormat::Jpeg)
        .quality(80)
        .capture(1.0, &still)
        .unwrap();
    assert!(captured.bytes > 0);
    let probe = ffmpeg.probe(&still).unwrap();
    assert_eq!(probe.video_stream().unwrap().width, Some(160));

    let frames = ffmpeg
        .thumbnails(&input)
        .width(80)
        .sequence(1.0, dir.join("frame-%03d.jpg"), 10)
        .unwrap();
    assert!(frames.len() >= 2, "got {} frames", frames.len());
    assert!(frames[0].path.ends_with("frame-001.jpg"));
}

#[test]
fn hls_export_writes_master_and_variants() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("hls");
    let input = common::generate_video(&dir, 3);
    let output_dir = dir.join("stream");
    let outcome = Ffmpeg::new()
        .hls(&input, &output_dir)
        .variants(vec![
            HlsVariant::new(144, 400, 64),
            HlsVariant::new(240, 800, 96),
        ])
        .segment_seconds(1)
        .run()
        .unwrap();
    assert!(outcome.master_playlist.exists());
    let master = std::fs::read_to_string(&outcome.master_playlist).unwrap();
    assert!(master.contains("v144/playlist.m3u8"));
    assert!(master.contains("v240/playlist.m3u8"));
    assert_eq!(outcome.variants.len(), 2);
    for variant in &outcome.variants {
        assert!(variant.playlist.exists());
        assert!(variant.segments >= 2, "segments {}", variant.segments);
        let playlist = std::fs::read_to_string(&variant.playlist).unwrap();
        assert!(playlist.contains("#EXT-X-ENDLIST"));
    }
}

#[test]
fn args_preview_shows_the_safety_flags() {
    if !common::binaries_available() {
        return;
    }
    let dir = common::temp_dir("args");
    let input = common::generate_video(&dir, 1);
    let args = Ffmpeg::new()
        .transcoder(&input, dir.join("out.mp4"))
        .fit_height(720)
        .args()
        .unwrap();
    let joined = args.join(" ");
    assert!(joined.contains("-protocol_whitelist file"), "{joined}");
    assert!(joined.contains("-map_metadata -1"), "{joined}");
    assert!(
        joined.contains("scale='trunc(min(16384,iw*720/ih)/2)*2':720"),
        "{joined}"
    );
    assert!(joined.contains("-max_pixels 268435456"), "{joined}");
    assert!(joined.contains("-movflags +faststart"), "{joined}");
    assert!(joined.contains(" -n "), "{joined}");
}
