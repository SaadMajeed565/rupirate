# rupirate-image-optimizer

## Contents

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Optimizing in place](#optimizing-in-place)
- [Optimizing to a separate file](#optimizing-to-a-separate-file)
- [Safe output](#safe-output)
  - [What gets published](#what-gets-published)
  - [What stays untouched](#what-stays-untouched)
- [Format detection](#format-detection)
- [Reading the report](#reading-the-report)
- [Timeouts](#timeouts)
- [Handling errors](#handling-errors)
  - [Aborting on failure](#aborting-on-failure)
  - [Deciding per failure](#deciding-per-failure)
- [Quality](#quality)
- [Custom chains and custom optimizers](#custom-chains-and-custom-optimizers)
  - [Custom chains](#custom-chains)
  - [Custom optimizers](#custom-optimizers)
- [Binary paths and options](#binary-paths-and-options)
- [Logging](#logging)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You use this crate to shrink images with the command-line tools that do the job best. You hand it a file, it detects the format from the file contents, and it runs the matching optimizers: jpegoptim for JPEG, pngquant then optipng for PNG, svgo for SVG, gifsicle for GIF, cwebp for WebP, and avifdec plus avifenc for AVIF.

The core pieces are:

- `OptimizerChain` in `src/lib.rs`: the chain, its policy, and the `optimize` and `optimize_to` entry points.
- `Optimizer` in `src/lib.rs`: one tool, its binary, its arguments, and the formats it handles.
- `Tool` in `src/lib.rs`: the seven built-in tools with their upstream default arguments.
- `ImageFormat` in `src/lib.rs`: the six formats, with content-based detection in `detect_format`.
- `OptimizationReport` in `src/lib.rs`: what ran, what was skipped, what failed, and the sizes.
- `OutputStatus` in `src/lib.rs`: whether safe output published the result.

The running example in this guide is a product photo your upload handler just saved to `uploads/photo.jpg`. You optimize it before you serve it, and you keep the original when you want a second file for the listing page.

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

Or depend on a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-image-optimizer = { path = "../rupirate-image-optimizer" }
```

Then install the optimizer binaries you need. On Debian and Ubuntu:

```sh
sudo apt-get install jpegoptim optipng pngquant gifsicle webp libavif-bin
npm install -g svgo
```

You do not need all seven tools. The chain skips the ones that are missing and reports them, so you install only the tools for the formats you serve. AVIF needs both `avifdec` and `avifenc` from libavif 0.9.3 or newer.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

You build a chain with `OptimizerChain::new` and call `optimize` on the photo:

```rust
use rupirate::image_optimizer::OptimizerChain;

let report = OptimizerChain::new().optimize("uploads/photo.jpg").unwrap();
println!("saved {} bytes", report.bytes_saved());
```

The call returns an `OptimizationReport`. It tells you whether anything ran, which tools were skipped because their binaries are missing, which tools failed, and the size before and after. A run succeeds even when every tool is missing: the report says `optimized` is `false` and lists all seven tools in `skipped`, and the file is untouched.

## Optimizing in place

The chain in `src/lib.rs` (`OptimizerChain::optimize`) overwrites the input file with the optimized version:

```rust
use rupirate::image_optimizer::OptimizerChain;

let report = OptimizerChain::new().optimize("uploads/photo.jpg").unwrap();
println!("{} -> {} bytes", report.size_before, report.size_after);
```

The tools write directly to the file, so a failure partway through can leave a partial or larger file behind. That matches upstream behavior. If you need a guarantee about the result, use [safe output](#safe-output) instead.

## Optimizing to a separate file

The chain in `src/lib.rs` (`OptimizerChain::optimize_to`) copies the input to the output path first, then optimizes the copy:

```rust
use rupirate::image_optimizer::OptimizerChain;

let report = OptimizerChain::new()
    .optimize_to("uploads/photo.jpg", "uploads/photo-small.jpg")
    .unwrap();
println!("wrote {}", report.output_path.display());
```

The input file is untouched. The report records both paths: `path` is the input and `output_path` is the destination. When the output is the same file as the input, this behaves exactly like `optimize`.

## Safe output

The chain in `src/lib.rs` (`OptimizerChain::safe_output`) optimizes a working copy beside the destination and publishes it only when the result is worth keeping:

```rust
use rupirate::image_optimizer::OptimizerChain;

let report = OptimizerChain::new()
    .safe_output(true)
    .optimize("uploads/photo.jpg")
    .unwrap();
match report.status {
    rupirate::image_optimizer::OutputStatus::Written => {
        println!("saved {} bytes", report.bytes_saved());
    }
    rupirate::image_optimizer::OutputStatus::KeptOriginal => {
        println!("no size reduction; kept the original");
    }
    rupirate::image_optimizer::OutputStatus::Discarded => {
        println!("an optimizer failed; kept the original");
    }
}
```

Safe output needs a writable directory beside the destination and roughly twice the file size in free space while the run is in progress. The working copy is a dotfile with mode 0600 on Unix, and it is removed on every path out of the run.

### What gets published

The candidate is published only when every optimizer that ran succeeded and the candidate is smaller than the original. Publishing is an atomic rename in the same directory, so a reader never sees a half-written file. The published file has a new inode but keeps the source file's permissions.

### What stays untouched

When the candidate is not smaller, or no optimizer ran, the original is kept and the status is `KeptOriginal`. When any optimizer failed, the candidate is discarded and the status is `Discarded`. In both cases an existing destination is left exactly as it was. For `optimize_to` with no size reduction, the output still gets a copy of the source, so the destination always exists after a successful run.

> [!WARNING]
> Safe output replaces the destination path. If the input is a symlink, the published file is a regular file and the link target is untouched.

## Format detection

The chain in `src/lib.rs` (`detect_format`) detects the format from the file contents, not the name:

```rust
use rupirate::image_optimizer::{ImageFormat, detect_format};
use std::path::Path;

let format = detect_format(Path::new("uploads/photo.jpg")).unwrap();
assert_eq!(format, ImageFormat::Jpeg);
assert_eq!(format.mime(), "image/jpeg");
```

A JPEG saved as `.png` is still treated as a JPEG, and a PNG saved as `.jpg` is still treated as a PNG. That matches upstream, which routes on the MIME type. SVG has no magic bytes, so it is the one format that falls back to the `.svg` extension. A file whose contents match no format is unsupported, even when its extension looks known: text saved as `.webp` returns `ImageOptimizerError::UnsupportedType`.

| Format | Tools, in order | Default arguments |
| --- | --- | --- |
| JPEG | jpegoptim | `-m85 --strip-all --all-progressive` |
| PNG | pngquant, optipng | pngquant `--quality=85 --force`, optipng `-i0 -o2 -quiet` |
| SVG | svgo | none (the tool's own defaults) |
| GIF | gifsicle | `-b -O3` |
| WebP | cwebp | `-m 6 -pass 10 -mt -q 90` |
| AVIF | avifdec, avifenc | `--min 0 --max 63 -s 4 -a end-usage=q -a cq-level=23 -a tune=ssim -j all` |

PNG runs two tools because pngquant is lossy quantization and optipng is lossless compression on top of it. AVIF runs two steps because avifenc cannot read AVIF input: avifdec decodes the file to a temporary PNG first, then avifenc re-encodes it. Both steps share the one timeout.

## Reading the report

The report in `src/lib.rs` (`OptimizationReport`) is the result of every run:

```rust
use rupirate::image_optimizer::OptimizerChain;

let report = OptimizerChain::new().optimize("uploads/photo.jpg").unwrap();
println!("optimized: {}", report.optimized);
println!("skipped: {:?}", report.skipped);
println!("failed: {:?}", report.failed);
println!("saved: {} bytes in {:?}", report.bytes_saved(), report.elapsed);
```

| Field | What it holds |
| --- | --- |
| `path` | The input file |
| `output_path` | Where the result was written (equals `path` for in-place runs) |
| `optimized` | `true` when at least one optimizer ran |
| `skipped` | Optimizer names whose binary is missing |
| `failed` | Optimizers that ran and failed, each with its error text |
| `size_before` | Size in bytes before optimization |
| `size_after` | Size in bytes after optimization |
| `status` | Whether the result was published (`OutputStatus`) |
| `elapsed` | Wall-clock time for the whole run |

`bytes_saved()` returns `size_before` minus `size_after`, or 0 when the file grew. `optimized` is `true` even when a later optimizer failed and safe output discarded the candidate: it means a tool ran, not that the result was published. Check `status` before you assume a file changed.

## Timeouts

The chain in `src/lib.rs` (`OptimizerChain::set_timeout`) gives each optimizer its own time budget:

```rust
use rupirate::image_optimizer::OptimizerChain;
use std::time::Duration;

let report = OptimizerChain::new()
    .set_timeout(Duration::from_secs(10))
    .optimize("uploads/photo.jpg")
    .unwrap();
```

The default is 60 seconds per optimizer. A timed-out optimizer is killed and handled like any other failure: it is logged, recorded in `report.failed`, and the chain continues unless you configured it to abort. AVIF decode and encode share one deadline. Pass `Duration::ZERO` to disable timeouts entirely.

> [!WARNING]
> Only the direct child process is killed on timeout. A tool that spawns its own children can leave them behind, and this crate cannot stop them.

## Handling errors

The chain in `src/lib.rs` (`OptimizerChain`) logs an optimizer failure and continues with the next optimizer by default. Validation errors and filesystem errors still return `Err` directly: a missing input file, an unsupported format, and a copy failure in `optimize_to` never reach the failure policy.

| Error | When it is returned |
| --- | --- |
| `Unreadable` | The input file does not exist or cannot be read |
| `UnsupportedType` | The contents match no supported format |
| `BinaryNotFound` | A binary vanished between the existence check and the spawn (a race) |
| `OptimizerFailed` | A tool exited with a non-zero status (only with `throws` or `on_error`) |
| `Timeout` | A tool ran longer than the timeout (only with `throws` or `on_error`) |
| `InvalidQuality` | A quality outside 0..=100 was passed to `with_quality` or `set_quality` |
| `Io` | Any other I/O error, such as a failed copy or rename |

### Aborting on failure

You call `throws(true)` to make the chain return the first failure as an error and stop:

```rust
use rupirate::image_optimizer::OptimizerChain;

let report = OptimizerChain::new()
    .throws(true)
    .optimize("uploads/photo.jpg")
    .unwrap();
```

A missing binary is a skip, not a failure, so `throws` does not abort on it. In direct mode the tools that already ran have already written to the file, so an aborted run can leave a partial result behind. Use [safe output](#safe-output) when that matters.

### Deciding per failure

You pass a closure to `on_error` to decide for yourself. The handler receives the error, the optimizer that failed, and the image being optimized. Return `Ok(())` to continue, or return `Err` to abort with that error:

```rust
use rupirate::image_optimizer::OptimizerChain;

let report = OptimizerChain::new()
    .on_error(|error, optimizer, image| {
        eprintln!("{} failed on {}: {error}", optimizer.name, image.display());
        Ok(())
    })
    .optimize("uploads/photo.jpg")
    .unwrap();
```

Calling `throws` replaces a custom handler, and calling `on_error` replaces `throws` (it sets it to `false`). A failure that the handler lets pass is still recorded in `report.failed`.

## Quality

The chain in `src/lib.rs` (`OptimizerChain::with_quality`) builds a default chain with one global quality, 0 to 100:

```rust
use rupirate::image_optimizer::OptimizerChain;

let chain = OptimizerChain::with_quality(75).unwrap();
let report = chain.optimize("uploads/photo.jpg").unwrap();
```

The quality is applied the way the upstream factory applies it: JPEG uses `-m75`, PNG uses `--quality=75`, WebP uses `-q 75`, and AVIF uses `-a cq-level=16`, computed as `round(63 - q * 0.63)`. The defaults vary by format when you do not set a quality: JPEG 85, PNG 85, WebP 90, AVIF cq-level 23.

You can also set the quality on a chain you already built:

```rust
use rupirate::image_optimizer::OptimizerChain;

let chain = OptimizerChain::new().set_quality(75).unwrap();
```

Only optimizers still using their default arguments are rewritten. If you replaced a tool's arguments with `set_options` or `with_options`, `set_quality` leaves that tool alone, so call it after you add custom optimizers. A quality over 100 returns `ImageOptimizerError::InvalidQuality`.

## Custom chains and custom optimizers

The chain in `src/lib.rs` (`OptimizerChain::empty` and `OptimizerChain::add_optimizer`) lets you build a chain with exactly the tools you want.

### Custom chains

You start from an empty chain and add the tools you want, with the arguments you want:

```rust
use rupirate::image_optimizer::{OptimizerChain, Tool};

let chain = OptimizerChain::empty()
    .add_optimizer(Tool::Jpegoptim.with_options(["--strip-all", "--all-progressive"]))
    .add_optimizer(Tool::Pngquant.with_options(["--force"]));
let report = chain.optimize("uploads/photo.jpg").unwrap();
```

`Tool::optimizer` builds a tool with its upstream defaults, and `Tool::with_options` replaces the defaults entirely. `get_optimizers` lists the configured optimizers in chain order without exposing the storage, and `optimizers_for` lists the ones that apply to a path by extension.

### Custom optimizers

You wrap any command-line tool in an `Optimizer` and add it to a chain:

```rust
use rupirate::image_optimizer::{ImageFormat, Optimizer, OptimizerChain};

let chain = OptimizerChain::empty().add_optimizer(
    Optimizer::new("mytool", "/usr/bin/mytool")
        .with_args(["--fast"])
        .for_formats([ImageFormat::Png]),
);
let report = chain.optimize("uploads/photo.png").unwrap();
```

A custom optimizer must accept the image path as its final argument, like jpegoptim, optipng, and gifsicle. Each argument is passed literally: pass `["-q", "85"]`, not `["-q 85"]`. The formats you declare in `for_formats` decide when it runs; an optimizer with no formats never runs. For a two-step tool like avifenc, use `with_decode_binary` to name the decoder: the chain runs the decoder first, then your tool.

## Binary paths and options

The chain in `src/lib.rs` resolves each binary by name through `PATH` by default. You override that in three ways.

You set one tool's binary path:

```rust
use rupirate::image_optimizer::OptimizerChain;

let chain = OptimizerChain::new()
    .jpegoptim("/opt/tools/jpegoptim")
    .avifdec("/opt/tools/avifdec");
```

There is one setter per tool: `jpegoptim`, `pngquant`, `optipng`, `svgo`, `gifsicle`, `cwebp`, `avifenc`, and `avifdec` for the AVIF decoder. Setting a binary for a tool that is not in the chain adds the tool with its default arguments.

You set the directory for all tools at once:

```rust
use rupirate::image_optimizer::OptimizerChain;

let chain = OptimizerChain::new().set_binary_path("/opt/tools");
```

Only binaries that are still bare names get the prefix. A tool with an explicit path is left alone.

You replace a tool's arguments entirely:

```rust
use rupirate::image_optimizer::OptimizerChain;

let chain = OptimizerChain::new().set_options("jpegoptim", ["-m75", "--strip-all"]);
```

An unknown tool name is ignored. Arguments you set this way are custom, so `set_quality` does not rewrite them.

## Logging

The crate in `src/lib.rs` logs through the `log` facade: `info` when a run starts and finishes, `debug` for each command it runs, and `warn` when a tool is skipped or fails. The crate sets up no logger itself. In your application, initialize one (for example `env_logger`) and set `RUST_LOG=rupirate_image_optimizer=debug` to see the commands and their output.

## Configuration

This crate has no environment variables, no config file, and no service provider. You configure everything on the chain. The defaults are:

| Setting | Method | Default |
| --- | --- | --- |
| Optimizers | `OptimizerChain::new` | All seven tools, upstream defaults |
| Timeout per optimizer | `set_timeout` | 60 seconds (`Duration::ZERO` disables it) |
| Abort on failure | `throws` | `false` (log and continue) |
| Failure handler | `on_error` | None |
| Safe output | `safe_output` | `false` |
| Quality | `with_quality` / `set_quality` | JPEG 85, PNG 85, WebP 90, AVIF cq-level 23 |
| Binary directory | `set_binary_path` | `PATH` lookup |
| Per-tool binary | `jpegoptim`, `pngquant`, `optipng`, `svgo`, `gifsicle`, `cwebp`, `avifenc`, `avifdec` | Bare binary name |
| Per-tool arguments | `set_options` | Upstream defaults (see [Format detection](#format-detection)) |

## Limitations

- The optimizers are external binaries. You must install them, and this crate never optimizes without them. A machine with no tools installed still runs: every tool is skipped and the file is untouched.
- The crate shells out to the tools. It does no image processing itself, so it cannot optimize a format without a tool for it, and it cannot validate that a file is a well-formed image beyond its magic bytes.
- Without safe output, a failure can leave a partial or larger file behind. Optimizers can also grow a file: pngquant grows tiny PNGs, and gifsicle can grow an already tight GIF.
- Safe output needs a writable directory beside the destination and roughly twice the file size in free space. It replaces the destination, so a symlink input becomes a regular file.
- A timeout kills only the direct child process. Descendants a tool spawns on its own are not killed.
- SVGO ships with no default options, so its output follows your installed SVGO version. SVGO 1 style options such as `--disable=cleanupIDs` do not apply to SVGO 3; pass the options your version needs with `set_options`.
- There is no Laravel integration in this crate: no service provider, no config file, no middleware, and no facade. It is a plain Rust library you call from your own code.
- This crate has never run in a real application. Its audit was the author's own, not an independent review.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-image-optimizer/LICENSE) in the repository.
