# rupirate-image-optimizer

Optimize images via CLI tools (jpegoptim, pngquant, optipng, svgo, gifsicle, cwebp, avifenc).

You point it at an image and it runs the right command-line optimizers for that format, in place or to a separate output file. It is inspired by Spatie `spatie/image-optimizer` for Laravel PHP, rebuilt natively in Rust with the same default tools and options. It is not affiliated with Spatie or Laravel.

## Features

- Seven optimizers: jpegoptim, pngquant, optipng, svgo, gifsicle, cwebp, and avifenc (with avifdec).
- Content-based format detection: a JPEG saved as `.png` is still optimized as a JPEG.
- Missing binaries are skipped and reported, not fatal: partial installs work.
- Failures are logged and the chain continues by default; `throws` or `on_error` aborts instead.
- Per-optimizer timeouts (60 seconds by default) so a hung tool cannot block you forever.
- Safe output mode publishes only a smaller, error-free result.
- Custom optimizers and custom chains: add any command-line tool for any format.
- Global quality setting applied to JPEG, PNG, WebP, and AVIF, like the upstream factory.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.3", features = ["image_optimizer"] }
```

```bash
# Or with cargo:
cargo add rupirate --features image_optimizer
```

Examples use the facade paths (`rupirate::image_optimizer::`). If you installed the crate directly, use `rupirate_image_optimizer::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-image-optimizer = "0.1.5"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-image-optimizer = { path = "../rupirate-image-optimizer" }
```

Install the optimizer binaries you need (Debian/Ubuntu):

```sh
sudo apt-get install jpegoptim optipng pngquant gifsicle webp libavif-bin
npm install -g svgo
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use rupirate::image_optimizer::OptimizerChain;

let report = OptimizerChain::new().optimize("uploads/photo.jpg").unwrap();
println!("saved {} bytes", report.bytes_saved());
println!("skipped: {:?}", report.skipped);
println!("failed: {:?}", report.failed);

// Keep the original and write the result elsewhere.
let report = OptimizerChain::new()
    .optimize_to("uploads/photo.jpg", "uploads/photo-small.jpg")
    .unwrap();
println!("wrote {} ({} bytes)", report.output_path.display(), report.size_after);

// Publish only a smaller, error-free result.
let report = OptimizerChain::new()
    .safe_output(true)
    .optimize("uploads/photo.jpg")
    .unwrap();
println!("status: {:?}, saved {} bytes", report.status, report.bytes_saved());
```

## Configuration

This crate has no environment variables, no config file, and no service provider. You configure everything on the `OptimizerChain`: `set_timeout`, `throws`, `on_error`, `safe_output`, `set_quality`, `set_binary_path`, and the per-tool binary setters. See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-image-optimizer/DOCUMENTATION.md) for the defaults.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-image-optimizer/DOCUMENTATION.md) for the full guide.

## Limitations

- The optimizers are external binaries: you must install them, and this crate never optimizes without them.
- Without safe output, a failure can leave a partial or larger file behind.
- AVIF needs both `avifdec` and `avifenc`; if either is missing, AVIF files are skipped.
- SVGO ships with no default options: it runs with the tool's own defaults, so its output follows your installed SVGO version.

## License

MIT
