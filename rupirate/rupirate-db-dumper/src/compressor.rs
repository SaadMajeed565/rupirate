use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

/// A compressor the dump output is piped through before it is written to a
/// file, following the upstream design: `program` is the compression
/// executable, `args` are its literal arguments, and `extension` is the
/// file extension the compressed output uses, without the dot. The
/// extension is not added to the output path automatically.
pub trait Compressor: Send + Sync {
    /// The compression executable, for example `gzip`.
    fn program(&self) -> PathBuf;
    /// Literal arguments for the compressor. Empty by default.
    fn args(&self) -> Vec<OsString> {
        Vec::new()
    }
    /// The extension for compressed output, for example `gz`.
    fn extension(&self) -> &str;
}

/// Compress a dump with the `gzip` binary. The `gzip` executable must be
/// installed on the machine running the dump.
#[derive(Debug, Clone, Copy, Default)]
pub struct GzipCompressor;

impl Compressor for GzipCompressor {
    fn program(&self) -> PathBuf {
        "gzip".into()
    }

    fn extension(&self) -> &str {
        "gz"
    }
}

/// Compress a dump with the `bzip2` binary. The `bzip2` executable must be
/// installed on the machine running the dump.
#[derive(Debug, Clone, Copy, Default)]
pub struct Bzip2Compressor;

impl Compressor for Bzip2Compressor {
    fn program(&self) -> PathBuf {
        "bzip2".into()
    }

    fn extension(&self) -> &str {
        "bz2"
    }
}

pub(crate) fn compressor_label(compressor: &Option<Arc<dyn Compressor>>) -> Option<String> {
    compressor
        .as_ref()
        .map(|c| format!("{} (. {})", c.program().display(), c.extension()))
}

/// Compress a dump with the `zstd` binary. The `zstd` executable
/// must be installed on the machine running the dump.
#[derive(Debug, Clone, Copy, Default)]
pub struct ZstdCompressor;

impl Compressor for ZstdCompressor {
    fn program(&self) -> PathBuf {
        "zstd".into()
    }

    fn args(&self) -> Vec<OsString> {
        // Read stdin, write stdout, stay quiet: `zstd` refuses to
        // write compressed output to a terminal without `-c`, and
        // our stdout is a pipe, but be explicit.
        vec!["-c".into(), "-q".into()]
    }

    fn extension(&self) -> &str {
        "zst"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressor_extensions() {
        assert_eq!(GzipCompressor.extension(), "gz");
        assert_eq!(GzipCompressor.program(), PathBuf::from("gzip"));
        assert_eq!(Bzip2Compressor.extension(), "bz2");
        assert_eq!(Bzip2Compressor.program(), PathBuf::from("bzip2"));
        assert_eq!(ZstdCompressor.extension(), "zst");
        assert_eq!(ZstdCompressor.program(), PathBuf::from("zstd"));
    }
}
