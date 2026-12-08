# Changelog

All notable changes to `rupirate-image-optimizer` will be documented in this file.

## [0.1.0] - 2026-12-08

- Initial release: optimize JPEG, PNG, GIF, SVG, WebP, and AVIF images via jpegoptim, pngquant, optipng, svgo, gifsicle, cwebp, and avifenc (with avifdec).
- Content-based format detection, per-optimizer timeouts (60s default), log-and-continue failures with `throws` and `on_error`, safe output mode, global quality setting, custom chains and custom optimizers, and `log`-facade logging.
