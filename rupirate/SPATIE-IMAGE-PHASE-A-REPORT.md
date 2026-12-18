# rupirate-spatie-image Phase A quality sweep (2026-12-15)

Crate: `rupirate-spatie-image` 0.1.5 to **0.2.0** (prepared
locally; nothing published, nothing pushed, no commit). Minor
bump: new API surface and behaviour fixes, with deprecated
aliases for every renamed name. The facade constraint for this
crate moved from `0.1` to `0.2` so the facade still resolves.

## DX / API

Before: one 2145-line `src/lib.rs` god-file held the error type,
format, fits, two identical nine-position enums (`CropPosition`
and `AlignPosition`), watermark options, the image type, every
operation, and the tests. Encode failures were flattened into
`InvalidArgument` strings, losing the codec error. No getters
for the chain settings; silent clamping constructors only.

After: `core.rs`, `transform.rs`, `effects.rs`,
`watermark.rs`, `encode.rs`, `format.rs`, `position.rs`,
`error.rs`. One `Position` concept (both old names are
deprecated aliases), `Orientation` for the EXIF tag values,
`ImageError::Encoding { source }` and `#[non_exhaustive]`,
`jpeg_quality` / `output_format` / `background_color` getters,
`try_new` / `try_solid`, `aspect_ratio` / `is_landscape` /
`is_portrait` / `is_square`, `inner`, `orient` /
`orientation_of`, `Format::quality` / `with_quality` / `Default`
plus `Display`/`FromStr` for `Format`, `Fit`, `Position`, and
`BorderType`, `Limits::new` and `with_max_*` builders, and
`width` / `height` builders on `WatermarkOptions`.

## Defects fixed (hostile pass)

1. **Cover/focal intermediate allocation.** `Fit::Crop` and
   `focal_crop` upscaled the whole image, then cropped: a wide
   strip fitted to a square allocated an intermediate far larger
   than source or target. Now the source is cropped first and
   the crop resized.
2. **`load_unlimited` trusted the extension** (`image::open`),
   unlike every other load path: format confusion. It now sniffs
   content like `load`; `from_bytes_unlimited` takes the same
   limits path so the 512 MiB allocation cap applies uniformly.
3. **Pixel cap bypass.** The header pre-check is best-effort; a
   header that could not be read or understated the size skipped
   the pixel cap, which the `image` crate's own limits do not
   enforce. The decoded size is now checked again.
4. **Watermark size options could exceed the limits.** A
   width-only or height-only resize computed the other side from
   the aspect ratio without clamping it, so a tall mark resized
   by width could allocate past the caps before the fit-to-image
   shrink. Both sides are now clamped.
5. **`Format::detect` false positives.** Hand-rolled magic
   prefixes called any text file starting with `BM` a BMP (and
   any 4-byte PNG prefix a PNG). Detection now uses the `image`
   crate's format guesser, like the sibling.
6. **Inconsistent zero caps**, as in the sibling: `0` now means
   no cap everywhere, `no_limits()` holds zeroes, and an absent
   cap reaches the decoder as absent instead of a strict
   `Some(u32::MAX)`.
7. **Edges.** NaN focal points meant the edge; they now mean the
   centre. A border that would pass the limits shrank by halving
   to a smaller-than-max size; it now shrinks to the largest
   fitting size. Oversized watermark padding slid the mark
   partly off-canvas on the top/left anchors; it now clamps
   inside, matching the bottom/right behaviour.
8. **Non-atomic save**, as in the sibling: encode first,
   `create_new` temporary file in the same directory, keep the
   old file's permissions, rename. A symlink at the target is
   replaced, not followed (documented).
9. **Packaging:** `DOCUMENTATION.md` was missing from the publish
   `include` list, so the published crate shipped without the
   guide its README links to. Added.
10. **Metadata leakage** was undocumented and untested.
    Re-encoding strips EXIF (including GPS), ICC, and text
    chunks; documented as a privacy feature and proven by test.

## Features added (Spatie v3 gaps)

`rotate_by` (arbitrary angles, grown canvas, bilinear,
limits-aware scale-down; the quarter-turn `rotate` /
`rotate_degrees` keep their exact, erroring contract), `hue`,
`saturation`, `opacity`, `flatten`, `trim`, `fill`,
`draw_rectangle`, `draw_circle`, `draw_line` (segment clipped
before rasterising), `draw_pixel`, `data_uri`, `base64_raw`,
`source_path`, `save_in_place` (upstream's argument-less
`save()`).

Blocked, documented with evidence: `text()` (needs a font
rasterizer and a font file; neither is bundled), `optimize()`
(belongs to `rupirate-image-optimizer`, which shells out to
`jpegoptim`/`pngquant`; duplicating it would couple the crates),
AVIF (heavy encoder dependency), animated frames (first frame
only), EXIF/ICC preservation (the `image` crate does not carry
them through decode/encode).

## Overlap with rupirate-image, and the recommendation

Stated honestly in both crates' README, DOCUMENTATION.md, and
crate docs. After this sweep the siblings are functionally
near-identical: same limits, EXIF handling, atomic saves, and
operation sets, with about 600 lines of limits/orientation/
rotation code duplicated because both publish standalone and
neither may depend on the other without pulling the framework
into the framework-free crate.

The remaining real differences are the ones that justify both
existing: API shape (Spatie `fit_mode`/`width_to`/`quality`
chain vs Intervention `cover`/`resize`/`encode(Format)`) and
integration (provider, config, and manager in `rupirate-image`;
no framework dependency here). Recommendation: keep both, as
the user directed, and position them exactly that way in the
docs, which this sweep does. If a future consolidation is ever
wanted, the clean path is a shared framework-free core crate
that both depend on, not deleting either API; that is a user
decision, not done here.

## Evidence

TBD-COUNTS

## Caveats

The crate has never run in a real app; the audit was the author's
own, not independent. No database or Redis is involved. Design
defaults (limits, atomic-save symlink behaviour, trim and
rotation semantics, base64 defaulting to the set format or PNG
rather than upstream's JPEG) are the author's, not the user's.
