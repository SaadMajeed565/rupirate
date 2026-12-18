# rupirate-image Phase A quality sweep (2026-12-15)

Crate: `rupirate-image` 0.2.1 to **0.3.0** (prepared locally;
nothing published, nothing pushed, no commit). Minor bump: new API
surface and behaviour fixes, with deprecated aliases for every
renamed name. The facade constraint for this crate moved from
`0.2` to `0.3` so the facade still resolves.

## DX / API

Before: one 1062-line `src/image.rs` god-file held the type and
every operation; `Position` had five anchors; EXIF orientation was
a magic `u8`; `ImageConfig::default_format()` and
`jpeg_quality()` shared names with the raw fields they parsed;
`ImageManager::encode(&image, Option<Format>)` made the caller
say "maybe"; no way to get the `DynamicImage` back out; silent
clamping constructors only.

After: `core.rs`, `transform.rs`, `effects.rs`,
`watermark.rs`, `encode.rs`, `position.rs`.
`WatermarkPosition` (nine positions, `Display`/`FromStr`,
`Position` deprecated alias), `Orientation` (`from_exif`,
`to_exif`, `from_bytes`, `Image::orient`, `orientation_of`),
`parsed_default_format` / `try_default_format` /
`clamped_jpeg_quality` (old names deprecated),
`encode_default` / `encode_as` / `save` / `save_as` on the
manager, `inner` / `into_inner`, `try_new` / `try_solid`,
`new_with_limits` / `solid_with_limits`, `aspect_ratio` /
`is_landscape` / `is_portrait` / `is_square`, `Format::mime_type`
plus `Display`/`FromStr`, `Limits::new` and `with_max_*`
builders.

## Defects fixed (hostile pass)

1. **Cover/focal intermediate allocation.** `cover` and
   `focal_crop` upscaled the whole image, then cropped: a
   16384x10 strip covered to a square allocated an intermediate
   far larger than source or target, defeating the limits story.
   Now the source is cropped first and the crop resized; no
   intermediate exceeds source or target.
2. **`open_oriented` read the whole file** (`fs::read`) before any
   limit check: a multi-GB hostile file OOMed the read. Now it
   decodes through `open` and reads only the first megabyte for
   the EXIF tag, matching the sibling.
3. **`open_unlimited` trusted the extension** (`image::open`
   infers format from the name), unlike every other open path:
   format confusion. It now sniffs content like `open`, and
   `read_unlimited` takes the same limits path so the 512 MiB
   allocation cap applies uniformly.
4. **Pixel cap bypass.** The header pre-check is best-effort
   (`if let Ok`); a header that could not be read or understated
   the size skipped the pixel cap, which the `image` crate's own
   limits do not enforce. The decoded size is now checked again.
5. **Manager ignored its own limits when creating.** `create` and
   `solid` clamped to the crate defaults, not the configured
   limits, so a tight app limit did not bind created images.
6. **Inconsistent zero caps.** Hand-built `Limits` with a `0` cap
   rejected everything in `check_dimensions` and clamped to 1 in
   `clamp_dimensions`, while config `0` meant unlimited. `0` now
   means no cap everywhere; `no_limits()` holds zeroes, and an
   absent cap reaches the decoder as absent instead of a strict
   `Some(u32::MAX)` a decoder may refuse as unsupported.
7. **Float and range edges.** `scale(NaN)` produced 1x1 and
   `scale(inf)` a clamped giant; non-finite or non-positive
   factors now leave the image unchanged, matching the sibling.
   NaN focal points meant the edge (via cast); they now mean the
   centre. `blur(0)` / `sharpen(0, _)` reached the `image` crate,
   which panics on unsharpen sigma 0; they are no-ops now.
   `brightness` and the sharpen threshold clamp. A border that
   would pass the limits shrank by halving to a smaller-than-max
   size; it now shrinks to the largest fitting size.
   `resize_width` / `resize_height` / `scale` land on the exact
   requested size instead of fitting inside a box.
8. **Non-atomic save.** `save` truncated the target with
   `fs::write`; a crash or full disk mid-write destroyed the old
   file. Saves now encode first, write a `create_new` temporary
   file in the same directory, keep the old file's permissions,
   and rename. A symlink at the target is replaced, not followed
   (documented).
9. **Metadata leakage** was undocumented and untested. Re-encoding
   strips EXIF (including GPS), ICC, and text chunks; that is now
   documented as a privacy feature and proven by test.

## Features added (Intervention gaps)

`rotate_degrees` / `rotate_degrees_on` (arbitrary angles, grown
canvas, bilinear, limits-aware scale-down), `cover_down`,
`scale_down`, `gamma`, `colorize`, `hue`, `saturation`,
`opacity`, `flatten`, `trim`, `fill`, `draw_rectangle`,
`draw_circle`, `draw_line` (segment clipped before rasterising,
so extreme coordinates are cheap), `draw_pixel`,
`encode_base64`, `data_url` (hand-written base64, no new
dependency), `save_as`, `source_path`, `save_in_place`.

Blocked, documented with evidence: text rendering (needs a font
rasterizer and a font file; neither is bundled), AVIF encoding
(the `image` crate's `avif` feature pulls a heavy encoder),
animated frames (first frame only), EXIF/ICC preservation (the
`image` crate does not carry them through decode/encode),
`optimize` (belongs to `rupirate-image-optimizer`).

## Overlap with rupirate-spatie-image

Stated honestly in the README, DOCUMENTATION.md, and crate docs:
the siblings now have the same limits, EXIF handling, atomic
saves, and most operations. The real difference is API shape
(Intervention vs Spatie) and integration (provider, config, and
manager here; framework-free there). Recommendation in the
spatie report; neither crate was merged or deleted.

## Evidence

TBD-COUNTS

## Caveats

The crate has never run in a real app; the audit was the author's
own, not independent. No database or Redis is involved. Design
defaults (limits, atomic-save symlink behaviour, trim and
rotation semantics) are the author's, not the user's.
