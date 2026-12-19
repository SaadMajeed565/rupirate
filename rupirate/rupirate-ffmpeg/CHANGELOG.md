# Changelog

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- First release: probing, typed transcode jobs with progress, thumbnails and frame sequences, and HLS exports through the `ffmpeg`/`ffprobe` binaries. Local-file inputs with a `file`-only protocol whitelist by default, opt-in policed `https` inputs, canonicalized paths with symlink and traversal refusal, metadata stripped by default, and timeout plus output-size caps enforced while jobs run.
