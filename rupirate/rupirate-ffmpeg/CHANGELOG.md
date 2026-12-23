# Changelog

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- First release: probing, typed transcode jobs with progress, thumbnails and frame sequences, and HLS exports through the `ffmpeg`/`ffprobe` binaries. Local-file inputs with a `file`-only protocol whitelist by default, opt-in policed `https` inputs, canonicalized paths with symlink and traversal refusal, metadata stripped by default, and timeout plus output-size caps enforced while jobs run.
