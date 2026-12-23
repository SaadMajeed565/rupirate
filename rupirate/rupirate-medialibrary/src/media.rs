//! The `Media` row and image conversions — pure logic, no framework.

use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageEncoder, ImageFormat};
use std::io::Cursor;

/// One attached file. `model_type` / `model_id` identify the owning model
/// (e.g. `post` / `42`), `collection_name` groups attachments
/// (`"images"`, `"downloads"`, ...), like Spatie Media Library.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, laravel::db::FromRow)]
pub struct Media {
    pub id: i64,
    /// Stable public identifier (UUID v4, generated on insert). Rows
    /// created before the 2026-12-06 migration have no UUID (`None`).
    pub uuid: Option<String>,
    pub model_type: String,
    pub model_id: i64,
    pub collection_name: String,
    pub name: String,
    pub file_name: String,
    pub mime_type: Option<String>,
    pub disk: String,
    pub size: i64,
    /// JSON array of conversion names generated for this file.
    #[db(json)]
    pub conversions: Option<Vec<String>>,
    /// Arbitrary JSON metadata (alt text, uploaded-by, ...).
    #[db(json)]
    pub custom_properties: Option<serde_json::Value>,
    /// Responsive variants: JSON object mapping a width to its file
    /// name, e.g. `{"320": "responsive-320w-photo.jpg"}`.
    #[db(json)]
    pub responsive_images: Option<serde_json::Value>,
    pub order_column: i64,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Media {
    /// One custom property by key (`None` when absent or when the
    /// stored properties are not a JSON object).
    pub fn custom_property(&self, key: &str) -> Option<&serde_json::Value> {
        self.custom_properties.as_ref()?.as_object()?.get(key)
    }

    /// The responsive widths generated for this media, ascending.
    pub fn responsive_widths(&self) -> Vec<u32> {
        let Some(map) = self.responsive_images.as_ref().and_then(|v| v.as_object()) else {
            return Vec::new();
        };
        let mut widths: Vec<u32> = map.keys().filter_map(|k| k.parse::<u32>().ok()).collect();
        widths.sort_unstable();
        widths
    }

    /// The stored file name of the responsive variant at `width`, if one
    /// was generated.
    pub fn responsive_file(&self, width: u32) -> Option<&str> {
        self.responsive_images
            .as_ref()?
            .as_object()?
            .get(&width.to_string())?
            .as_str()
    }
}

/// How a conversion fits the source image into its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConversionFit {
    /// Scale to fit inside the box, preserving aspect ratio (default,
    /// the historical behaviour of `Conversion::new`).
    #[default]
    Fit,
    /// Scale to fill the box, then center-crop to the exact dimensions.
    Crop,
    /// Stretch to the exact dimensions, ignoring aspect ratio.
    Exact,
}

/// Where a watermark sits on the converted image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WatermarkPosition {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
    Center,
}

/// An image watermark: another image blended over the conversion.
#[derive(Debug, Clone, PartialEq)]
pub struct Watermark {
    /// Watermark image bytes (any format the `image` crate reads).
    pub image: Vec<u8>,
    /// Where it sits on the converted image.
    pub position: WatermarkPosition,
    /// Opacity from 0.0 (invisible) to 1.0 (opaque).
    pub opacity: f32,
}

impl Watermark {
    /// A watermark at the default position (bottom-right) and opacity
    /// (0.5).
    pub fn new(image: Vec<u8>) -> Self {
        Self {
            image,
            position: WatermarkPosition::default(),
            opacity: 0.5,
        }
    }
}

/// One image conversion: a manipulation chain applied to an image,
/// e.g. a thumbnail. `Conversion::new(name, w, h)` is the fit
/// shorthand: scale to fit inside the `w` x `h` box, keeping the
/// original format. Chain builder methods to add more steps.
#[derive(Debug, Clone, PartialEq)]
pub struct Conversion {
    /// Conversion name, used in the file name and URL.
    pub name: String,
    /// Maximum width / height; the image is scaled to fit inside the box.
    pub width: u32,
    pub height: u32,
    /// How the image is fitted into the box.
    pub fit: ConversionFit,
    /// Output format. `None` keeps the original image's format (the
    /// default); set it explicitly to force PNG, JPEG, WebP, or GIF.
    pub format: Option<ImageFormat>,
    /// JPEG quality, 1-100 (default 85 when unset). WebP output is
    /// lossless in the `image` crate, so quality is ignored for WebP;
    /// PNG and GIF ignore it too.
    pub quality: Option<u8>,
    /// Sharpen amount (unsharp-mask sigma); `None` means no sharpening.
    pub sharpen: Option<f32>,
    /// Gaussian blur sigma; `None` means no blur.
    pub blur: Option<f32>,
    /// Convert to grayscale.
    pub grayscale: bool,
    /// An image watermark blended over the conversion, if any.
    pub watermark: Option<Watermark>,
    /// When true, this conversion is generated by a queued job
    /// (`GenerateMediaConversions`) instead of synchronously in
    /// `add_media`.
    pub queued: bool,
    /// Collections this conversion applies to. Empty means every
    /// collection; otherwise the conversion only runs for the listed
    /// collections.
    pub collections: Vec<String>,
}

/// Largest conversion dimension (width or height) the library will
/// generate. Matches the decode cap, so a conversion can never ask
/// for an image larger than one the library would accept as input;
/// larger requests are clamped instead of allocating unboundedly.
pub const MAX_CONVERSION_DIMENSION: u32 = 8_192;

/// Largest sharpen/blur sigma honoured. Larger (or non-finite)
/// values are clamped: an unbounded Gaussian kernel is a CPU and
/// memory denial of service, not an image effect.
pub const MAX_EFFECT_SIGMA: f32 = 100.0;

/// Largest conversion output, in pixels (4096 x 4096). The
/// per-dimension cap alone allows 8192 x 8192 = 67M pixels, and a
/// hundred such conversions is a CPU and memory denial of service;
/// larger boxes are scaled down proportionally to this budget.
pub const MAX_CONVERSION_PIXELS: u64 = 16_777_216;

/// Largest watermark image honoured, in bytes. A watermark is
/// decoded for every conversion that uses it, and a queued
/// conversion carries it in the job payload.
pub const MAX_WATERMARK_BYTES: usize = 8 * 1024 * 1024;

/// Scale a width/height box down to the pixel budget, preserving
/// the aspect ratio.
fn cap_pixel_budget(width: u32, height: u32) -> (u32, u32) {
    let pixels = width as u64 * height as u64;
    if pixels <= MAX_CONVERSION_PIXELS {
        return (width, height);
    }
    let scale = (MAX_CONVERSION_PIXELS as f64 / pixels as f64).sqrt();
    (
        ((width as f64 * scale) as u32).max(1),
        ((height as f64 * scale) as u32).max(1),
    )
}

fn clamp_sigma(sigma: f32) -> f32 {
    if sigma.is_finite() {
        sigma.clamp(0.0, MAX_EFFECT_SIGMA)
    } else {
        0.0
    }
}

impl Conversion {
    pub fn new(name: impl Into<String>, width: u32, height: u32) -> Self {
        Self {
            name: name.into(),
            width: width.clamp(1, MAX_CONVERSION_DIMENSION),
            height: height.clamp(1, MAX_CONVERSION_DIMENSION),
            fit: ConversionFit::default(),
            format: None,
            quality: None,
            sharpen: None,
            blur: None,
            grayscale: false,
            watermark: None,
            queued: false,
            collections: Vec::new(),
        }
    }

    /// Crop to fill the box, then center-crop to the exact dimensions.
    pub fn crop(mut self) -> Self {
        self.fit = ConversionFit::Crop;
        self
    }

    /// Stretch to the exact dimensions, ignoring aspect ratio.
    pub fn exact(mut self) -> Self {
        self.fit = ConversionFit::Exact;
        self
    }

    /// Force the output format (PNG, JPEG, WebP, or GIF). Without this
    /// the conversion keeps the original image's format.
    pub fn format(mut self, format: ImageFormat) -> Self {
        self.format = Some(format);
        self
    }

    /// JPEG quality, 1-100 (clamped). Ignored for non-JPEG output.
    pub fn quality(mut self, quality: u8) -> Self {
        self.quality = Some(quality.clamp(1, 100));
        self
    }

    /// Sharpen the image (unsharp-mask sigma, e.g. `1.0`).
    pub fn sharpen(mut self, amount: f32) -> Self {
        self.sharpen = Some(clamp_sigma(amount));
        self
    }

    /// Blur the image (Gaussian sigma, e.g. `2.0`).
    pub fn blur(mut self, sigma: f32) -> Self {
        self.blur = Some(clamp_sigma(sigma));
        self
    }

    /// Convert the image to grayscale.
    pub fn grayscale(mut self) -> Self {
        self.grayscale = true;
        self
    }

    /// Blend an image watermark over the conversion (bottom-right,
    /// 50% opacity by default — see `Watermark` for position and
    /// opacity).
    pub fn watermark(mut self, watermark: Watermark) -> Self {
        self.watermark = Some(watermark);
        self
    }

    /// Generate this conversion on the queue instead of synchronously
    /// in `add_media`.
    pub fn queued(mut self) -> Self {
        self.queued = true;
        self
    }

    /// Only run this conversion for the listed collections (like
    /// Spatie's `performOnCollections`). An empty list means every
    /// collection.
    pub fn perform_on_collections(
        mut self,
        collections: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.collections = collections.into_iter().map(|c| c.into()).collect();
        self
    }

    /// Whether this conversion applies to `collection`: yes when its
    /// collection list is empty or contains the collection.
    pub fn applies_to_collection(&self, collection: &str) -> bool {
        self.collections.is_empty() || self.collections.iter().any(|c| c == collection)
    }

    /// The format this conversion's bytes are encoded in: the explicit
    /// format when set, else the original image's format from its MIME
    /// type, else PNG.
    pub fn output_format(&self, original_mime: Option<&str>) -> ImageFormat {
        if let Some(format) = self.format {
            return format;
        }
        original_mime
            .and_then(mime_to_image_format)
            .unwrap_or(ImageFormat::Png)
    }

    /// The file-name extension matching the output bytes (e.g. a JPEG
    /// original's thumbnail gets `.jpg`, not `.png`).
    pub fn output_extension(&self, original_mime: Option<&str>) -> &'static str {
        format_extension(self.output_format(original_mime))
    }

    /// File name of the converted file, e.g. `thumb-photo.jpg`.
    /// Both parts are sanitized to a single path segment, so a
    /// caller-supplied conversion name or file name cannot escape the
    /// conversions directory with `../`. Kept for backward
    /// compatibility: it reuses the original file name (and therefore
    /// its extension) verbatim. New code should use
    /// [`Conversion::file_name_for`], whose extension matches the
    /// output bytes.
    pub fn file_name(&self, original: &str) -> String {
        format!(
            "{}-{}",
            sanitize_file_name(&self.name),
            sanitize_file_name(original)
        )
    }

    /// File name of the converted file with an extension matching the
    /// output bytes: `thumb-photo.jpg` for a JPEG original (or for an
    /// explicit JPEG format), `thumb-photo.webp` for WebP, and so on.
    /// The original extension is replaced; a file name without an
    /// extension gains one.
    pub fn file_name_for(&self, original: &str, original_mime: Option<&str>) -> String {
        let stem = file_stem(original);
        format!(
            "{}-{}.{}",
            sanitize_file_name(&self.name),
            sanitize_file_name(&stem),
            self.output_extension(original_mime)
        )
    }
}

/// The file-name stem: everything before the last `.` (the whole name
/// when there is no extension, or when the name starts with a dot).
fn file_stem(file_name: &str) -> String {
    let base = sanitize_file_name(file_name);
    match base.rfind('.') {
        Some(0) | None => base,
        Some(at) => base[..at].to_string(),
    }
}

/// The file-name extension for an encoded image format.
fn format_extension(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        ImageFormat::WebP => "webp",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        _ => "png",
    }
}

/// The encodable image format for a MIME type, or `None` when the type
/// is not an image this crate can encode (SVG, AVIF, ICO, ...).
pub fn mime_to_image_format(mime: &str) -> Option<ImageFormat> {
    match mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "image/png" => Some(ImageFormat::Png),
        "image/jpeg" | "image/jpg" => Some(ImageFormat::Jpeg),
        "image/gif" => Some(ImageFormat::Gif),
        "image/webp" => Some(ImageFormat::WebP),
        "image/bmp" | "image/x-ms-bmp" => Some(ImageFormat::Bmp),
        "image/tiff" | "image/tif" => Some(ImageFormat::Tiff),
        _ => None,
    }
}

/// File name of a responsive variant at `width`: e.g.
/// `responsive-320w-photo.jpg`, with the extension matching the
/// output bytes (the original format).
pub fn responsive_file_name(width: u32, original: &str, original_mime: Option<&str>) -> String {
    let format = original_mime
        .and_then(mime_to_image_format)
        .unwrap_or(ImageFormat::Png);
    format!(
        "responsive-{width}w-{}.{}",
        sanitize_file_name(&file_stem(original)),
        format_extension(format)
    )
}

/// Reduce a caller-supplied file name to a single safe path segment:
/// everything up to the last `/` or `\` is dropped, so `../`, absolute
/// paths, and Windows-style traversals can never escape the directory
/// it is joined onto. Empty, `.`, and `..` results become `"file"`.
pub fn sanitize_file_name(file_name: &str) -> String {
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or("").trim();
    // Strip NULs / other controls: a `\0` in the name truncates on many
    // OS path APIs and can hide a different extension after the NUL.
    let cleaned: String = base.chars().filter(|c| !c.is_control()).collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "file".to_string()
    } else {
        cleaned
    }
}

/// Refuse a stored file name a web server could execute or serve
/// as active content under a mismatched type. The disk root is
/// commonly served statically by extension, whatever the stored
/// MIME row says: PNG bytes named `shell.php` are a shell to a PHP
/// server, and PNG bytes named `page.html` are a page. Server-
/// executable and server-config names are refused outright
/// (including a dangerous middle segment — Apache walks
/// `shell.php.xxx` back to the PHP handler — trailing dots/spaces
/// Windows strips, and `:` alternate-data-stream names).
/// Active-content extensions (`.html`, `.svg`, `.js`, ...) are
/// allowed only when the detected MIME actually is that type, so
/// real HTML/SVG/JS assets still store.
pub(crate) fn validate_stored_file_name(file_name: &str, mime: Option<&str>) -> Result<(), String> {
    const EXECUTABLE: &[&str] = &[
        "php", "php3", "php4", "php5", "php6", "php7", "php8", "phps", "phtml", "phar", "asp",
        "aspx", "asax", "ascx", "ashx", "asmx", "axd", "asa", "cer", "cdx", "jsp", "jspx", "jhtml",
        "jspa", "jsw", "jsv", "jspf", "cfm", "cgi", "fcgi", "shtml", "shtm", "stm", "cfc", "pl",
        "perl", "py", "pyc", "rb", "rhtml", "erb", "sh", "bash", "zsh", "ksh", "exe", "dll", "com",
        "bat", "cmd", "ps1", "vbs", "vbe", "jse", "wsf", "wsh", "msi", "jar", "war", "swf",
        "htaccess",
    ];
    if file_name.contains(':') {
        return Err(format!(
            "media file_name `{file_name}` must not contain ':'"
        ));
    }
    let lower = file_name.trim_end_matches(['.', ' ']).to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        ".htaccess" | "web.config" | ".user.ini" | "php.ini" | ".htpasswd"
    ) {
        return Err(format!(
            "media file_name `{file_name}` is a server configuration name"
        ));
    }
    // ';' is a path-parameter separator to some servers:
    // `shell.php;.jpg` and `shell.php;foo` reach the PHP handler,
    // so it separates extension segments exactly like '.'.
    let normalized = lower.replace(';', ".");
    let mut segments = normalized.split('.');
    let _stem = segments.next();
    let extensions: Vec<&str> = segments.collect();
    if extensions.iter().any(|ext| EXECUTABLE.contains(ext)) {
        return Err(format!(
            "media file_name `{file_name}` has a server-executable extension"
        ));
    }
    // Active content in ANY non-final segment (`page.html.jpg`,
    // `x.svg.png`, `x.js.txt`): servers that walk extensions, and
    // content sniffers, can still serve it as the active type.
    const ACTIVE: &[&str] = &[
        "html", "htm", "xhtml", "hta", "svg", "xml", "xsl", "xslt", "js", "mjs",
    ];
    if extensions.len() > 1
        && extensions[..extensions.len() - 1]
            .iter()
            .any(|ext| ACTIVE.contains(ext))
    {
        return Err(format!(
            "media file_name `{file_name}` has an active-content extension in a non-final segment"
        ));
    }
    let Some(final_ext) = extensions.last() else {
        return Ok(());
    };
    let mime_base = mime
        .map(|m| {
            m.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    let active_ok = match *final_ext {
        "html" | "htm" | "xhtml" | "hta" => {
            mime_base == "text/html" || mime_base == "application/xhtml+xml"
        }
        "svg" => mime_base == "image/svg+xml",
        "xml" | "xsl" | "xslt" => mime_base == "application/xml" || mime_base == "text/xml",
        "js" | "mjs" => mime_base == "text/javascript" || mime_base == "application/javascript",
        _ => return Ok(()),
    };
    if active_ok {
        Ok(())
    } else {
        Err(format!(
            "media file_name `{file_name}` extension does not match its content type"
        ))
    }
}

/// Percent-encode one URL path segment, mirroring the framework's
/// `encode_segment` (alphanumerics and `-._~` pass through, every
/// other byte becomes `%XX`). Used by `MediaLibrary::url` (L1) so a
/// file name containing `?`, `#`, or a space cannot inject a query
/// string or fragment into a generated URL.
pub fn percent_encode_segment(segment: &str) -> String {
    let mut encoded = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// The family a MIME type belongs to, for the sniff check in
/// `resolve_mime_type`. Types in the same family are interchangeable
/// (a JPEG claimed as PNG, a Markdown file claimed as plain text);
/// a claim in a different family is rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MimeFamily {
    Image,
    Html,
    Text,
    Binary,
}

fn mime_family(mime: &str) -> MimeFamily {
    let base = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if base.starts_with("image/") {
        return MimeFamily::Image;
    }
    if base == "text/html" || base == "application/xhtml+xml" {
        return MimeFamily::Html;
    }
    if base.starts_with("text/")
        || matches!(
            base.as_str(),
            "application/json"
                | "application/xml"
                | "application/javascript"
                | "application/x-javascript"
        )
    {
        return MimeFamily::Text;
    }
    MimeFamily::Binary
}

fn ascii_lowercase_prefix(bytes: &[u8], max: usize) -> String {
    bytes[..bytes.len().min(max)]
        .iter()
        .map(|b| b.to_ascii_lowercase() as char)
        .collect()
}

fn ascii_contains_ci(haystack: &[u8], needle: &str) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    let needle: Vec<u8> = needle.bytes().map(|b| b.to_ascii_lowercase()).collect();
    haystack.windows(needle.len()).any(|w| {
        w.iter()
            .zip(&needle)
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
    })
}

fn is_plain_text(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes)
        .map(|s| {
            s.chars()
                .all(|c| !c.is_control() || matches!(c, '\t' | '\n' | '\r'))
        })
        .unwrap_or(false)
}

/// Opening tags a browser's content sniffing treats as HTML.
/// A file opening with any of these (after BOM/whitespace) is
/// HTML, whatever it is claimed or named as.
const HTML_OPENING_TAGS: &[&str] = &[
    "html",
    "head",
    "body",
    "title",
    "base",
    "link",
    "meta",
    "style",
    "script",
    "noscript",
    "template",
    "slot",
    "div",
    "span",
    "p",
    "a",
    "img",
    "picture",
    "source",
    "iframe",
    "embed",
    "object",
    "param",
    "video",
    "audio",
    "track",
    "canvas",
    "map",
    "area",
    "svg",
    "math",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "table",
    "caption",
    "colgroup",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "td",
    "th",
    "form",
    "button",
    "input",
    "label",
    "select",
    "textarea",
    "option",
    "fieldset",
    "legend",
    "header",
    "footer",
    "nav",
    "main",
    "aside",
    "section",
    "article",
    "address",
    "ul",
    "ol",
    "li",
    "dl",
    "dt",
    "dd",
    "pre",
    "code",
    "blockquote",
    "figure",
    "figcaption",
    "details",
    "summary",
    "em",
    "strong",
    "small",
    "sub",
    "sup",
    "i",
    "b",
    "u",
    "s",
    "br",
    "hr",
    "wbr",
];

/// Whether lowercased text opens with HTML markup: a doctype, a
/// comment, or a known tag followed by a tag boundary (so
/// `<division>` in prose is not a `<div>`).
fn opens_with_html(lower: &str) -> bool {
    if lower.starts_with("<!doctype html") || lower.starts_with("<!--") {
        return true;
    }
    HTML_OPENING_TAGS.iter().any(|tag| {
        lower
            .strip_prefix('<')
            .and_then(|rest| rest.strip_prefix(tag))
            .is_some_and(|rest| {
                rest.is_empty()
                    || rest.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/')
            })
    })
}

/// Whether lowercased text contains active markup anywhere
/// (for the image-claim recheck over plain-text detections).
fn contains_active_markup(lower: &str) -> bool {
    if lower.contains("<!--") || lower.contains("<!doctype html") || lower.contains("<?xml") {
        return true;
    }
    HTML_OPENING_TAGS.iter().any(|tag| {
        let needle = format!("<{tag}");
        lower.match_indices(&needle).any(|(index, _)| {
            let rest = &lower[index + needle.len()..];
            rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/')
        })
    })
}

/// Whether bytes look like no-BOM UTF-16 text whose first
/// non-whitespace unit is `<` (bounded scan). Every unit must be
/// ASCII in the given endianness, so binary data does not match.
fn wide_markup_prefix(bytes: &[u8], big_endian: bool) -> bool {
    let mut index = 0;
    while index + 1 < bytes.len().min(128) {
        let (lo, hi) = if big_endian {
            (bytes[index + 1], bytes[index])
        } else {
            (bytes[index], bytes[index + 1])
        };
        if hi != 0 || lo == 0 {
            return false;
        }
        if lo == b'<' {
            return index > 0;
        }
        if !lo.is_ascii_whitespace() {
            return false;
        }
        index += 2;
    }
    false
}

/// Decode the prefix of UTF-16/32 text (BOM-marked, or the
/// `<\0` / `\0<` no-BOM patterns browsers also sniff) to a
/// String for markup detection. `None` when the bytes are not
/// wide-encoded text.
fn decode_wide_prefix(bytes: &[u8]) -> Option<String> {
    let (unit, big_endian, skip): (usize, bool, usize) =
        if bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) {
            (4, false, 4)
        } else if bytes.starts_with(&[0x00, 0x00, 0xFE, 0xFF]) {
            (4, true, 4)
        } else if bytes.starts_with(&[0xFF, 0xFE]) {
            (2, false, 2)
        } else if bytes.starts_with(&[0xFE, 0xFF]) {
            (2, true, 2)
        } else if bytes.len() >= 4 && bytes[0] == b'<' && bytes[1] == 0 && bytes[3] == 0 {
            (2, false, 0)
        } else if bytes.len() >= 4 && bytes[0] == 0 && bytes[1] == b'<' && bytes[2] == 0 {
            (2, true, 0)
        } else if wide_markup_prefix(bytes, false) {
            // No BOM, leading whitespace/comment units before '<':
            // browsers still sniff UTF-16 markup here.
            (2, false, 0)
        } else if wide_markup_prefix(bytes, true) {
            (2, true, 0)
        } else {
            return None;
        };
    let body = &bytes[skip..bytes.len().min(skip + unit * 2048)];
    let mut out = String::new();
    if unit == 2 {
        let units: Vec<u16> = body
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                if big_endian {
                    u16::from_be_bytes([c[0], c[1]])
                } else {
                    u16::from_le_bytes([c[0], c[1]])
                }
            })
            .collect();
        out = String::from_utf16_lossy(&units);
    } else {
        for c in body.as_chunks::<4>().0 {
            let code = if big_endian {
                u32::from_be_bytes([c[0], c[1], c[2], c[3]])
            } else {
                u32::from_le_bytes([c[0], c[1], c[2], c[3]])
            };
            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
        }
    }
    Some(out)
}

/// Sniff a MIME type from the bytes themselves. Returns `None` when
/// the bytes match no known signature (opaque binary) — the caller's
/// claim is then trusted as-is. Raster images are detected by magic
/// bytes through the `image` crate's guesser; PDF, ZIP, and gzip by
/// their signatures; SVG, XML, and HTML by their opening markup;
/// anything else that is valid printable text is `text/plain`.
pub fn detect_mime(bytes: &[u8]) -> Option<String> {
    if let Ok(reader) = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format() {
        if let Some(format) = reader.format() {
            let mime = match format {
                ImageFormat::Png => Some("image/png"),
                ImageFormat::Jpeg => Some("image/jpeg"),
                ImageFormat::Gif => Some("image/gif"),
                ImageFormat::WebP => Some("image/webp"),
                ImageFormat::Bmp => Some("image/bmp"),
                ImageFormat::Tiff => Some("image/tiff"),
                ImageFormat::Ico => Some("image/x-icon"),
                ImageFormat::Avif => Some("image/avif"),
                ImageFormat::Qoi => Some("image/qoi"),
                ImageFormat::Tga => Some("image/tga"),
                ImageFormat::Dds => Some("image/vnd.ms-dds"),
                ImageFormat::OpenExr => Some("image/exr"),
                ImageFormat::Hdr => Some("image/vnd.radiance"),
                ImageFormat::Farbfeld => Some("image/farbfeld"),
                ImageFormat::Pnm => Some("image/x-portable-anymap"),
                _ => None,
            };
            if let Some(mime) = mime {
                return Some(mime.to_string());
            }
        }
    }
    if bytes.starts_with(b"%PDF-") {
        return Some("application/pdf".to_string());
    }
    if bytes.starts_with(b"PK\x03\x04")
        || bytes.starts_with(b"PK\x05\x06")
        || bytes.starts_with(b"PK\x07\x08")
    {
        return Some("application/zip".to_string());
    }
    if bytes.starts_with(&[0x1F, 0x8B]) {
        return Some("application/gzip".to_string());
    }
    // UTF-16/32 markup: NUL bytes defeat the ASCII sniff below,
    // but browsers recognise the BOM/pattern and sniff it back to
    // active HTML/SVG. Decode the prefix and judge it as text.
    if let Some(decoded) = decode_wide_prefix(bytes) {
        let lower = decoded.trim_start().to_ascii_lowercase();
        if lower.starts_with("<svg")
            || (lower.starts_with("<?xml") && lower[..lower.len().min(1024)].contains("<svg"))
        {
            return Some("image/svg+xml".to_string());
        }
        if lower.starts_with("<?xml") {
            return Some("application/xml".to_string());
        }
        if opens_with_html(&lower) {
            return Some("text/html".to_string());
        }
        // Wide-encoded non-markup text is still text.
        return Some("text/plain".to_string());
    }
    // Text-based formats: strip a UTF-8 BOM and leading whitespace.
    let mut text = bytes;
    if text.starts_with(&[0xEF, 0xBB, 0xBF]) {
        text = &text[3..];
    }
    let mut start = 0;
    while start < text.len() && text[start].is_ascii_whitespace() {
        start += 1;
    }
    let text = &text[start..];
    let lower = ascii_lowercase_prefix(text, 64);
    if lower.starts_with("<svg")
        || (lower.starts_with("<?xml") && ascii_contains_ci(&text[..text.len().min(1024)], "<svg"))
    {
        return Some("image/svg+xml".to_string());
    }
    if lower.starts_with("<?xml") {
        return Some("application/xml".to_string());
    }
    if opens_with_html(&lower) {
        return Some("text/html".to_string());
    }
    if is_plain_text(bytes) {
        return Some("text/plain".to_string());
    }
    None
}

/// Reconcile a caller-supplied MIME type with the sniffed content
/// type (M4).
///
/// - No claim: store the sniffed type (or nothing when undetectable).
/// - Claim in the same family as the sniffed type: keep the claim
///   (a JPEG claimed as PNG, Markdown claimed as plain text).
/// - Claim in a different family: reject — an HTML file claimed as an
///   image, or an image claimed as HTML, must not be stored under the
///   wrong type, or an app serving by stored MIME serves attacker
///   content under a chosen Content-Type.
/// - Sniffed type is `text/plain` or undetectable: the claim is kept —
///   plain text is the fallback bucket for all text, and opaque binary
///   cannot be checked.
pub fn resolve_mime_type(claimed: Option<&str>, bytes: &[u8]) -> Result<Option<String>, String> {
    let detected = detect_mime(bytes);
    let Some(claimed) = claimed.map(str::trim).filter(|c| !c.is_empty()) else {
        return Ok(detected);
    };
    // A claim is stored and may be copied into a Content-Type header
    // by the application: cap it and refuse control characters, so a
    // claim can never smuggle a header line or bloat the row.
    if claimed.chars().count() > 255 || claimed.chars().any(|c| c.is_control()) {
        return Err("claimed MIME type is invalid".to_string());
    }
    // HTML and SVG claims are only honoured when the bytes actually
    // sniff as that type. Text that merely contains markup later in
    // the file sniffs as plain text; storing it as text/html (or
    // image/svg+xml) would serve attacker markup under an active
    // content type.
    let claimed_base = claimed
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let active_claim = mime_family(claimed) == MimeFamily::Html
        || claimed_base == "image/svg+xml"
        || claimed_base == "image/svg";
    let Some(detected) = detected.as_deref() else {
        if active_claim {
            return Err(format!(
                "media content does not match the claimed MIME type: claimed `{claimed}`, detected `unknown`"
            ));
        }
        return Ok(Some(claimed.to_string()));
    };
    if detected == "text/plain" {
        // Markup that does not open the file still sniffs as plain
        // text, but a browser serving it under an image type can
        // sniff it back to active SVG/HTML. An image claim over
        // bytes carrying active markup early in the file is
        // refused; the same bytes claimed as text stay text.
        if mime_family(claimed) == MimeFamily::Image {
            let head = &bytes[..bytes.len().min(4096)];
            let head_lower = ascii_lowercase_prefix(head, head.len());
            let wide_lower = decode_wide_prefix(head)
                .map(|decoded| decoded.to_ascii_lowercase())
                .unwrap_or_default();
            if contains_active_markup(&head_lower) || contains_active_markup(&wide_lower) {
                return Err(format!(
                    "media content does not match the claimed MIME type: claimed `{claimed}`, detected `{detected}`"
                ));
            }
        }
        if active_claim {
            return Err(format!(
                "media content does not match the claimed MIME type: claimed `{claimed}`, detected `{detected}`"
            ));
        }
        return Ok(Some(claimed.to_string()));
    }
    // SVG is active markup, not a raster image: sharing the image
    // family must not let it hide behind a PNG/JPEG claim (a
    // browser sniffing it back to SVG runs its script).
    if detected == "image/svg+xml" && claimed_base != "image/svg+xml" && claimed_base != "image/svg"
    {
        return Err(format!(
            "media content does not match the claimed MIME type: claimed `{claimed}`, detected `{detected}`"
        ));
    }
    if mime_family(claimed) == mime_family(detected) {
        Ok(Some(claimed.to_string()))
    } else {
        Err(format!(
            "media content does not match the claimed MIME type: claimed `{claimed}`, detected `{detected}`"
        ))
    }
}

/// Decode bytes into an image with the same limits as conversions.
/// Public so callers can decode once and generate several conversions
/// from the result (L7) instead of decoding per conversion.
pub fn decode_image(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    decode_limited_image(bytes)
}

/// Encode an image in `format`. JPEG honours `quality` (default 85);
/// WebP is lossless-only in the `image` crate, so quality is ignored
/// for WebP; PNG, GIF, BMP, and TIFF ignore it too.
fn encode_image(
    img: &image::DynamicImage,
    format: ImageFormat,
    quality: Option<u8>,
) -> Result<Vec<u8>, String> {
    let mut out = Cursor::new(Vec::new());
    match format {
        ImageFormat::Jpeg => {
            let rgb = img.to_rgb8();
            JpegEncoder::new_with_quality(&mut out, quality.unwrap_or(85).clamp(1, 100))
                .write_image(
                    rgb.as_raw(),
                    rgb.width(),
                    rgb.height(),
                    ExtendedColorType::Rgb8,
                )
                .map_err(|_| "failed to encode conversion".to_string())?;
        }
        ImageFormat::WebP => {
            let rgba = img.to_rgba8();
            WebPEncoder::new_lossless(&mut out)
                .write_image(
                    rgba.as_raw(),
                    rgba.width(),
                    rgba.height(),
                    ExtendedColorType::Rgba8,
                )
                .map_err(|_| "failed to encode conversion".to_string())?;
        }
        ImageFormat::Png | ImageFormat::Gif | ImageFormat::Bmp | ImageFormat::Tiff => {
            img.write_to(&mut out, format)
                .map_err(|_| "failed to encode conversion".to_string())?;
        }
        _ => return Err("unsupported output format for conversions".to_string()),
    }
    Ok(out.into_inner())
}

/// Blend a watermark over `base` (mutated in place). The watermark is
/// scaled down when it is larger than the base image, and its alpha
/// channel is multiplied by the configured opacity.
fn apply_watermark(base: &mut image::DynamicImage, watermark: &Watermark) -> Result<(), String> {
    if watermark.image.len() > MAX_WATERMARK_BYTES {
        return Err("watermark image exceeds the size limit".to_string());
    }
    let overlay = decode_image(&watermark.image)?;
    let mut rgba = overlay.to_rgba8();
    // Scale the watermark down to at most the base image's size.
    let scale = (base.width() as f32 / rgba.width().max(1) as f32)
        .min(base.height() as f32 / rgba.height().max(1) as f32)
        .min(1.0);
    if scale < 1.0 {
        let width = ((rgba.width() as f32 * scale).round() as u32).max(1);
        let height = ((rgba.height() as f32 * scale).round() as u32).max(1);
        rgba = image::imageops::resize(&rgba, width, height, image::imageops::FilterType::Triangle);
    }
    let opacity = if watermark.opacity.is_finite() {
        watermark.opacity.clamp(0.0, 1.0)
    } else {
        0.0
    };
    for pixel in rgba.pixels_mut() {
        pixel.0[3] = ((pixel.0[3] as f32) * opacity) as u8;
    }
    let (x, y) = match watermark.position {
        WatermarkPosition::TopLeft => (0, 0),
        WatermarkPosition::TopRight => (base.width().saturating_sub(rgba.width()), 0),
        WatermarkPosition::BottomLeft => (0, base.height().saturating_sub(rgba.height())),
        WatermarkPosition::BottomRight => (
            base.width().saturating_sub(rgba.width()),
            base.height().saturating_sub(rgba.height()),
        ),
        WatermarkPosition::Center => (
            base.width().saturating_sub(rgba.width()) / 2,
            base.height().saturating_sub(rgba.height()) / 2,
        ),
    };
    let mut base_rgba = base.to_rgba8();
    image::imageops::overlay(&mut base_rgba, &rgba, x as i64, y as i64);
    *base = image::DynamicImage::ImageRgba8(base_rgba);
    Ok(())
}

/// Apply a conversion's manipulation chain to an already-decoded
/// image, returning the encoded bytes. The output format is the
/// conversion's explicit format, else the original image's format
/// from `original_mime`, else PNG — so a JPEG original's thumbnail
/// is JPEG bytes named `.jpg`, not PNG bytes named `.jpg`.
pub fn generate_conversion_from_image_with_mime(
    img: &image::DynamicImage,
    conversion: &Conversion,
    original_mime: Option<&str>,
) -> Result<Vec<u8>, String> {
    // Clamp again here: the fields are public, so a caller (or a
    // hostile queue payload) can bypass `Conversion::new`.
    let (width, height) = cap_pixel_budget(
        conversion.width.clamp(1, MAX_CONVERSION_DIMENSION),
        conversion.height.clamp(1, MAX_CONVERSION_DIMENSION),
    );
    let mut img = match conversion.fit {
        ConversionFit::Fit => img.thumbnail(width, height),
        ConversionFit::Crop => {
            img.resize_to_fill(width, height, image::imageops::FilterType::Triangle)
        }
        ConversionFit::Exact => {
            img.resize_exact(width, height, image::imageops::FilterType::Triangle)
        }
    };
    if let Some(amount) = conversion.sharpen {
        img = img.unsharpen(clamp_sigma(amount), 0);
    }
    if let Some(sigma) = conversion.blur {
        img = img.blur(clamp_sigma(sigma));
    }
    if conversion.grayscale {
        img = img.grayscale();
    }
    if let Some(watermark) = &conversion.watermark {
        apply_watermark(&mut img, watermark)?;
    }
    encode_image(
        &img,
        conversion.output_format(original_mime),
        conversion.quality,
    )
}

/// Apply a conversion's manipulation chain to an already-decoded
/// image, returning the encoded bytes. Without an original MIME type
/// the format defaults to PNG unless the conversion sets one
/// explicitly; prefer
/// [`generate_conversion_from_image_with_mime`] when the original
/// MIME is known so the extension matches the bytes.
pub fn generate_conversion_from_image(
    img: &image::DynamicImage,
    conversion: &Conversion,
) -> Result<Vec<u8>, String> {
    generate_conversion_from_image_with_mime(img, conversion, None)
}

/// Apply a conversion to `bytes` (any format the `image` crate
/// reads), returning the encoded bytes. The output format follows
/// the sniffed original format unless the conversion sets one
/// explicitly. Returns an error when the bytes are not a readable
/// image, or when decoding would exceed the size limits.
pub fn generate_conversion(bytes: &[u8], conversion: &Conversion) -> Result<Vec<u8>, String> {
    let img = decode_image(bytes)?;
    let mime = detect_mime(bytes);
    generate_conversion_from_image_with_mime(&img, conversion, mime.as_deref())
}

/// One responsive variant of an already-decoded image: scaled to
/// `width` pixels wide, aspect ratio preserved, encoded in the
/// original format. Widths at or above the original width are
/// refused (no upscaling).
pub fn generate_responsive_variant(
    img: &image::DynamicImage,
    width: u32,
    original_mime: Option<&str>,
) -> Result<Vec<u8>, String> {
    if width == 0 || width >= img.width() {
        return Err("responsive width must be smaller than the original".to_string());
    }
    let ratio = width as f64 / img.width() as f64;
    let height = ((img.height() as f64 * ratio).round() as u32).max(1);
    let (width, height) = cap_pixel_budget(width, height);
    let resized = img.resize_exact(width, height, image::imageops::FilterType::Triangle);
    let format = original_mime
        .and_then(mime_to_image_format)
        .unwrap_or(ImageFormat::Png);
    encode_image(&resized, format, None)
}

/// Decode-check (with the same limits as conversions) whether bytes are a
/// supported raster image. Used to avoid trusting caller-supplied MIME alone.
pub fn bytes_are_convertible_image(bytes: &[u8]) -> bool {
    decode_image(bytes).is_ok()
}

/// The conversions generated for every image by default.
pub fn default_conversions() -> Vec<Conversion> {
    vec![
        Conversion::new("thumb", 150, 150),
        Conversion::new("preview", 800, 800),
    ]
}

/// Whether a MIME type is an image we can generate conversions for.
///
/// Deliberately excludes `image/svg+xml`: SVG is not rasterized by the
/// `image` crate, and serving uploaded SVG under an image MIME is an XSS
/// footgun when the app copies `mime_type` into `Content-Type`.
pub fn is_image_mime(mime_type: Option<&str>) -> bool {
    mime_type.is_some_and(|m| {
        // Judge the type itself, not its parameters:
        // `image/svg+xml; charset=utf-8` is still SVG.
        let base = m
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        base.starts_with("image/") && !matches!(base.as_str(), "image/svg+xml" | "image/svg")
    })
}

/// Whether a MIME type can be rendered to a preview image for
/// conversions: PDFs (first page via `pdftoppm`) and videos (a frame
/// via `ffmpeg`). The renderers are external binaries; when one is
/// missing the media simply gets no conversions.
pub fn is_renderable_mime(mime_type: Option<&str>) -> bool {
    mime_type.is_some_and(|m| {
        let base = m
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        base == "application/pdf" || base.starts_with("video/")
    })
}

/// Hard caps for decoding untrusted uploads: a crafted "image" that
/// expands to gigabytes must not take the process down.
const MAX_IMAGE_DIMENSION: u32 = 8_192;
const MAX_IMAGE_ALLOC_BYTES: u64 = 64 * 1024 * 1024;

fn decode_limited_image(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    let reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "unreadable image".to_string())?;
    let mut reader = reader;
    if let Some(format) = reader.format() {
        match format {
            ImageFormat::Png
            | ImageFormat::Jpeg
            | ImageFormat::WebP
            | ImageFormat::Gif
            | ImageFormat::Bmp
            | ImageFormat::Tiff => {}
            _ => return Err("unsupported image format".to_string()),
        }
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_IMAGE_ALLOC_BYTES);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|_| "failed to decode image".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_bytes(width: u32, height: u32) -> Vec<u8> {
        let img = image::RgbImage::new(width, height);
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut out, ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn conversion_file_name_prefixes_the_name() {
        assert_eq!(
            Conversion::new("thumb", 150, 150).file_name("photo.jpg"),
            "thumb-photo.jpg"
        );
    }

    #[test]
    fn image_mime_detection() {
        assert!(is_image_mime(Some("image/png")));
        assert!(is_image_mime(Some("image/jpeg")));
        assert!(!is_image_mime(Some("application/pdf")));
        assert!(!is_image_mime(Some("image/svg+xml")));
        assert!(!is_image_mime(None));
    }

    #[test]
    fn conversion_rejects_dimensions_above_limit() {
        let bytes = png_bytes(MAX_IMAGE_DIMENSION + 1, 1);
        assert!(generate_conversion(&bytes, &Conversion::new("thumb", 100, 100)).is_err());
    }

    #[test]
    fn mime_spoof_does_not_count_as_convertible() {
        assert!(!bytes_are_convertible_image(b"not an image"));
    }

    #[test]
    fn conversion_resizes_inside_the_box() {
        let bytes = png_bytes(400, 200);
        let out = generate_conversion(&bytes, &Conversion::new("thumb", 100, 100)).unwrap();
        let img = image::load_from_memory(&out).unwrap();
        assert_eq!(img.width(), 100);
        assert_eq!(img.height(), 50);
    }

    #[test]
    fn conversion_rejects_non_images() {
        assert!(generate_conversion(b"not an image", &Conversion::new("thumb", 100, 100)).is_err());
    }

    #[test]
    fn url_segments_are_percent_encoded() {
        assert_eq!(percent_encode_segment("photo.png"), "photo.png");
        assert_eq!(
            percent_encode_segment("a b.png?x=1#frag"),
            "a%20b.png%3Fx%3D1%23frag"
        );
        assert_eq!(percent_encode_segment("caf\u{e9}.png"), "caf%C3%A9.png");
        assert_eq!(percent_encode_segment("a+b%c"), "a%2Bb%25c");
    }

    #[test]
    fn mime_is_detected_from_content() {
        assert_eq!(detect_mime(&png_bytes(4, 4)).as_deref(), Some("image/png"));
        assert_eq!(
            detect_mime(b"%PDF-1.7 rest").as_deref(),
            Some("application/pdf")
        );
        assert_eq!(
            detect_mime(b"PK\x03\x04 rest").as_deref(),
            Some("application/zip")
        );
        assert_eq!(
            detect_mime(b"<script>alert(1)</script>").as_deref(),
            Some("text/html")
        );
        assert_eq!(
            detect_mime(b"<!DOCTYPE html><html></html>").as_deref(),
            Some("text/html")
        );
        assert_eq!(
            detect_mime(b"<svg xmlns=\"x\"></svg>").as_deref(),
            Some("image/svg+xml")
        );
        assert_eq!(detect_mime(b"plain words").as_deref(), Some("text/plain"));
        assert_eq!(detect_mime(&[0x00, 0x01, 0x02, 0xFF]), None);
    }

    #[test]
    fn mime_mismatch_across_families_is_rejected() {
        // HTML bytes claimed as an image: rejected (stored XSS vector).
        assert!(resolve_mime_type(Some("image/png"), b"<script>alert(1)</script>").is_err());
        // Image bytes claimed as HTML: rejected.
        assert!(resolve_mime_type(Some("text/html"), &png_bytes(4, 4)).is_err());
        // Same family, different subtype: the claim is kept.
        assert_eq!(
            resolve_mime_type(Some("image/png"), &png_bytes(4, 4))
                .unwrap()
                .as_deref(),
            Some("image/png")
        );
        // Plain text is the fallback bucket: any text claim is kept.
        assert_eq!(
            resolve_mime_type(Some("text/markdown"), b"# hello")
                .unwrap()
                .as_deref(),
            Some("text/markdown")
        );
        assert_eq!(
            resolve_mime_type(Some("image/png"), b"<?php echo 1;")
                .unwrap()
                .as_deref(),
            Some("image/png")
        );
        // No claim: the sniffed type is stored.
        assert_eq!(
            resolve_mime_type(None, &png_bytes(4, 4))
                .unwrap()
                .as_deref(),
            Some("image/png")
        );
        assert_eq!(resolve_mime_type(None, &[0x00, 0x01]).unwrap(), None);
    }

    #[test]
    fn decode_once_generates_many_conversions() {
        let bytes = png_bytes(400, 200);
        let img = decode_image(&bytes).unwrap();
        let thumb =
            generate_conversion_from_image(&img, &Conversion::new("thumb", 100, 100)).unwrap();
        let preview =
            generate_conversion_from_image(&img, &Conversion::new("preview", 200, 200)).unwrap();
        assert_eq!(image::load_from_memory(&thumb).unwrap().width(), 100);
        assert_eq!(image::load_from_memory(&preview).unwrap().width(), 200);
    }

    fn jpeg_bytes(width: u32, height: u32) -> Vec<u8> {
        let img = image::RgbImage::new(width, height);
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut out, ImageFormat::Jpeg)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn conversion_keeps_the_original_format_by_default() {
        // A JPEG original's conversion is JPEG bytes (magic FF D8),
        // not PNG — and its file name carries .jpg.
        let bytes = jpeg_bytes(400, 200);
        let out = generate_conversion(&bytes, &Conversion::new("thumb", 100, 100)).unwrap();
        assert_eq!(&out[..2], &[0xFF, 0xD8]);
        let conversion = Conversion::new("thumb", 100, 100);
        assert_eq!(
            conversion.file_name_for("photo.jpg", Some("image/jpeg")),
            "thumb-photo.jpg"
        );
        assert_eq!(
            conversion.file_name_for("photo.png", Some("image/png")),
            "thumb-photo.png"
        );
        // An explicit format overrides the original.
        let webp = Conversion::new("thumb", 100, 100).format(ImageFormat::WebP);
        assert_eq!(
            webp.file_name_for("photo.jpg", Some("image/jpeg")),
            "thumb-photo.webp"
        );
        let out = generate_conversion(&bytes, &webp).unwrap();
        assert_eq!(detect_mime(&out).as_deref(), Some("image/webp"));
        // The legacy file_name keeps the original name verbatim.
        assert_eq!(
            Conversion::new("thumb", 150, 150).file_name("photo.jpg"),
            "thumb-photo.jpg"
        );
    }

    #[test]
    fn conversion_crop_and_exact_dimensions() {
        let bytes = png_bytes(400, 200);
        let img = decode_image(&bytes).unwrap();
        let cropped = generate_conversion_from_image_with_mime(
            &img,
            &Conversion::new("square", 100, 100).crop(),
            Some("image/png"),
        )
        .unwrap();
        let decoded = image::load_from_memory(&cropped).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (100, 100));
        let stretched = generate_conversion_from_image_with_mime(
            &img,
            &Conversion::new("wide", 100, 100).exact(),
            Some("image/png"),
        )
        .unwrap();
        let decoded = image::load_from_memory(&stretched).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (100, 100));
        // Fit (the default) preserves aspect ratio.
        let fitted = generate_conversion_from_image_with_mime(
            &img,
            &Conversion::new("thumb", 100, 100),
            Some("image/png"),
        )
        .unwrap();
        let decoded = image::load_from_memory(&fitted).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (100, 50));
    }

    #[test]
    fn conversion_grayscale_and_quality() {
        let mut rgb = image::RgbImage::new(10, 10);
        for pixel in rgb.pixels_mut() {
            *pixel = image::Rgb([200, 30, 30]);
        }
        let bytes = {
            let mut out = Cursor::new(Vec::new());
            image::DynamicImage::ImageRgb8(rgb)
                .write_to(&mut out, ImageFormat::Png)
                .unwrap();
            out.into_inner()
        };
        let img = decode_image(&bytes).unwrap();
        let gray = generate_conversion_from_image_with_mime(
            &img,
            &Conversion::new("thumb", 10, 10).grayscale(),
            Some("image/png"),
        )
        .unwrap();
        let decoded = image::load_from_memory(&gray).unwrap().to_rgb8();
        let pixel = decoded.get_pixel(0, 0);
        assert_eq!(pixel.0[0], pixel.0[1]);
        assert_eq!(pixel.0[1], pixel.0[2]);
        // JPEG quality is honoured: a low-quality encode stays valid.
        let low = generate_conversion_from_image_with_mime(
            &img,
            &Conversion::new("thumb", 10, 10)
                .format(ImageFormat::Jpeg)
                .quality(10),
            Some("image/png"),
        )
        .unwrap();
        assert_eq!(&low[..2], &[0xFF, 0xD8]);
    }

    #[test]
    fn conversion_watermark_is_blended() {
        let mut rgb = image::RgbImage::new(100, 100);
        for pixel in rgb.pixels_mut() {
            *pixel = image::Rgb([0, 0, 0]);
        }
        let base = {
            let mut out = Cursor::new(Vec::new());
            image::DynamicImage::ImageRgb8(rgb)
                .write_to(&mut out, ImageFormat::Png)
                .unwrap();
            out.into_inner()
        };
        let mut mark = image::RgbImage::new(20, 20);
        for pixel in mark.pixels_mut() {
            *pixel = image::Rgb([255, 255, 255]);
        }
        let mark_bytes = {
            let mut out = Cursor::new(Vec::new());
            image::DynamicImage::ImageRgb8(mark)
                .write_to(&mut out, ImageFormat::Png)
                .unwrap();
            out.into_inner()
        };
        let img = decode_image(&base).unwrap();
        let out = generate_conversion_from_image_with_mime(
            &img,
            &Conversion::new("thumb", 100, 100).watermark(Watermark::new(mark_bytes)),
            Some("image/png"),
        )
        .unwrap();
        let decoded = image::load_from_memory(&out).unwrap().to_rgb8();
        // Bottom-right corner (watermark) is brightened; top-left is not.
        assert!(decoded.get_pixel(95, 95).0[0] > 100);
        assert_eq!(decoded.get_pixel(0, 0).0[0], 0);
    }

    #[test]
    fn responsive_variant_scales_by_width_only() {
        let bytes = png_bytes(400, 200);
        let img = decode_image(&bytes).unwrap();
        let out = generate_responsive_variant(&img, 100, Some("image/png")).unwrap();
        let decoded = image::load_from_memory(&out).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (100, 50));
        // No upscaling: a width at or above the original is refused.
        assert!(generate_responsive_variant(&img, 400, Some("image/png")).is_err());
        assert!(generate_responsive_variant(&img, 800, Some("image/png")).is_err());
        assert_eq!(
            responsive_file_name(320, "photo.jpg", Some("image/jpeg")),
            "responsive-320w-photo.jpg"
        );
    }

    #[test]
    fn conversion_encodes_gif_bmp_and_tiff() {
        let bytes = png_bytes(20, 20);
        for format in [ImageFormat::Gif, ImageFormat::Bmp, ImageFormat::Tiff] {
            let out = generate_conversion(&bytes, &Conversion::new("thumb", 10, 10).format(format))
                .unwrap();
            assert_eq!(
                detect_mime(&out).as_deref(),
                Some(match format {
                    ImageFormat::Gif => "image/gif",
                    ImageFormat::Bmp => "image/bmp",
                    ImageFormat::Tiff => "image/tiff",
                    _ => unreachable!(),
                })
            );
        }
        // An unsupported output format (AVIF) fails instead of
        // producing corrupt bytes.
        assert!(generate_conversion(
            &bytes,
            &Conversion::new("thumb", 10, 10).format(ImageFormat::Avif)
        )
        .is_err());
    }

    #[test]
    fn conversion_file_name_edge_cases() {
        let conversion = Conversion::new("thumb", 100, 100);
        // No extension: one is added.
        assert_eq!(
            conversion.file_name_for("photo", Some("image/jpeg")),
            "thumb-photo.jpg"
        );
        // A leading dot is not an extension.
        assert_eq!(
            conversion.file_name_for(".hidden", Some("image/png")),
            "thumb-.hidden.png"
        );
        // Multiple dots: only the last extension is replaced.
        assert_eq!(
            conversion.file_name_for("archive.tar.png", Some("image/jpeg")),
            "thumb-archive.tar.jpg"
        );
    }

    #[test]
    fn mime_to_format_mapping() {
        assert_eq!(mime_to_image_format("image/jpeg"), Some(ImageFormat::Jpeg));
        assert_eq!(mime_to_image_format("image/svg+xml"), None);
        assert_eq!(mime_to_image_format("application/pdf"), None);
        assert!(is_renderable_mime(Some("application/pdf")));
        assert!(is_renderable_mime(Some("video/mp4")));
        assert!(!is_renderable_mime(Some("image/png")));
    }

    #[test]
    fn conversion_dimensions_and_sigmas_are_clamped() {
        let huge = Conversion::new("huge", u32::MAX, u32::MAX)
            .blur(f32::INFINITY)
            .sharpen(f32::NAN);
        assert_eq!(huge.width, MAX_CONVERSION_DIMENSION);
        assert_eq!(huge.height, MAX_CONVERSION_DIMENSION);
        assert_eq!(huge.blur, Some(0.0));
        assert_eq!(huge.sharpen, Some(0.0));
        // Public fields can bypass the builder; generation clamps too
        // and still produces a bounded image.
        let mut bypass = Conversion::new("exact", 10, 10).exact();
        bypass.width = u32::MAX;
        bypass.height = 10;
        bypass.blur = Some(f32::INFINITY);
        let img = decode_image(&png_bytes(4, 4)).unwrap();
        let out =
            generate_conversion_from_image_with_mime(&img, &bypass, Some("image/png")).unwrap();
        let decoded = image::load_from_memory(&out).unwrap();
        assert_eq!(decoded.width(), MAX_CONVERSION_DIMENSION);
        assert_eq!(decoded.height(), 10);
        // The pixel budget caps an 8192x8192 box at 4096x4096.
        assert_eq!(cap_pixel_budget(8192, 8192), (4096, 4096));
        assert_eq!(cap_pixel_budget(100, 50), (100, 50));
    }

    #[test]
    fn active_mime_claims_need_matching_content() {
        // Markup later in a text file sniffs as plain text; it must
        // not be stored as HTML or SVG.
        assert!(resolve_mime_type(Some("text/html"), b"hello <script>alert(1)</script>").is_err());
        assert!(resolve_mime_type(Some("image/svg+xml"), b"hello <svg onload=alert(1)>").is_err());
        // Opaque binary claimed as HTML is refused too.
        assert!(resolve_mime_type(Some("text/html"), &[0x00, 0x01, 0x02]).is_err());
        // Real HTML claimed as HTML still works.
        assert_eq!(
            resolve_mime_type(Some("text/html"), b"<html><body>x</body></html>")
                .unwrap()
                .as_deref(),
            Some("text/html")
        );
        // Oversized or control-bearing claims are refused outright.
        let long = format!("image/{}", "x".repeat(300));
        assert!(resolve_mime_type(Some(&long), &png_bytes(4, 4)).is_err());
        assert!(resolve_mime_type(Some("image/png\r\nX-Injected: 1"), &png_bytes(4, 4)).is_err());
        // Active markup later in a text file claimed as an image is
        // refused (browser content sniffing), but claimed as text
        // it stays text.
        assert!(resolve_mime_type(Some("image/png"), b"hello <svg onload=alert(1)>").is_err());
        assert!(
            resolve_mime_type(Some("image/png"), b"<!--x--><script>alert(1)</script>").is_err()
        );
        assert_eq!(
            resolve_mime_type(Some("text/plain"), b"hello <svg onload=alert(1)>")
                .unwrap()
                .as_deref(),
            Some("text/plain")
        );
        // SVG with parameters is still SVG, never a convertible image.
        assert!(!is_image_mime(Some("image/svg+xml; charset=utf-8")));
        assert!(is_renderable_mime(Some("application/pdf; name=x.pdf")));
    }

    #[test]
    fn media_helpers_read_custom_properties_and_responsive_map() {
        let mut media = Media {
            id: 1,
            uuid: Some("u".to_string()),
            model_type: "post".to_string(),
            model_id: 1,
            collection_name: "images".to_string(),
            name: "photo".to_string(),
            file_name: "photo.jpg".to_string(),
            mime_type: Some("image/jpeg".to_string()),
            disk: "local".to_string(),
            size: 10,
            conversions: Some(vec!["thumb".to_string()]),
            custom_properties: Some(serde_json::json!({"alt": "A photo"})),
            responsive_images: Some(
                serde_json::json!({"640": "responsive-640w-photo.jpg", "320": "responsive-320w-photo.jpg"}),
            ),
            order_column: 0,
            created_at: laravel::time::Timestamp::now(),
            updated_at: laravel::time::Timestamp::now(),
        };
        assert_eq!(
            media.custom_property("alt").and_then(|v| v.as_str()),
            Some("A photo")
        );
        assert!(media.custom_property("missing").is_none());
        assert_eq!(media.responsive_widths(), vec![320, 640]);
        assert_eq!(
            media.responsive_file(320),
            Some("responsive-320w-photo.jpg")
        );
        assert!(media.responsive_file(999).is_none());
        media.responsive_images = None;
        assert!(media.responsive_widths().is_empty());
    }

    #[test]
    fn security_active_double_extensions_and_semicolons_refused() {
        for name in [
            "page.html.jpg",
            "x.svg.png",
            "x.js.txt",
            "x.xml.jpg",
            "x.htm.png",
            "x.xhtml.jpg",
            "shell.php;.jpg",
            "shell.php;foo",
            "shell.php6.jpg",
            "x.jspx",
            "x.jhtml",
            "x.cgi",
            "x.fcgi",
            "x.asax",
            "x.ascx",
            "x.shtml",
            "x.shtm",
            "x.stm",
        ] {
            assert!(
                validate_stored_file_name(name, Some("image/jpeg")).is_err(),
                "accepted {name}"
            );
        }
        // Final active extension with matching type still stores;
        // shtml never does, even claimed as HTML.
        assert!(validate_stored_file_name("page.html", Some("text/html")).is_ok());
        assert!(validate_stored_file_name("icon.svg", Some("image/svg+xml")).is_ok());
        assert!(validate_stored_file_name("page.shtml", Some("text/html")).is_err());
        assert!(validate_stored_file_name("photo.jpg", Some("image/jpeg")).is_ok());
    }

    #[test]
    fn security_html_sniffing_covers_fragment_tags_and_utf16() {
        for bytes in [
            b"<div onclick=x>hi".as_slice(),
            b"<a href=x>hi".as_slice(),
            b"<iframe src=x>".as_slice(),
            b"<h1>hi".as_slice(),
            b"<!-- c --><script>alert(1)</script>".as_slice(),
            b"  <table><tr><td>x".as_slice(),
            b"<form action=x>".as_slice(),
            b"<svg onload=alert(1)>".as_slice(),
        ] {
            assert_eq!(
                detect_mime(bytes).as_deref(),
                Some(if bytes.starts_with(b"<svg") {
                    "image/svg+xml"
                } else {
                    "text/html"
                }),
                "{bytes:?}"
            );
            assert!(resolve_mime_type(Some("image/png"), bytes).is_err());
        }
        // UTF-16LE/BE, BOM and no-BOM, whitespace and comment forms.
        let utf16 = |text: &str, be: bool, bom: bool| -> Vec<u8> {
            let mut out = Vec::new();
            if bom {
                out.extend_from_slice(if be { &[0xFE, 0xFF] } else { &[0xFF, 0xFE] });
            }
            for unit in text.encode_utf16() {
                out.extend_from_slice(&if be {
                    unit.to_be_bytes()
                } else {
                    unit.to_le_bytes()
                });
            }
            out
        };
        for bytes in [
            utf16("  <!--c--><div>x", false, false),
            utf16("\n<div>x", true, false),
            utf16("<!--c--><p>x", false, true),
            utf16(" <iframe src=x>", true, true),
        ] {
            assert_eq!(
                detect_mime(&bytes).as_deref(),
                Some("text/html"),
                "{bytes:?}"
            );
            assert!(resolve_mime_type(Some("image/png"), &bytes).is_err());
        }
        // Markup later in text claimed as an image is refused too.
        assert!(resolve_mime_type(Some("image/png"), b"hello <div>x</div>").is_err());
        assert!(resolve_mime_type(Some("image/png"), b"hello <a href=x>y</a>").is_err());
    }
}
