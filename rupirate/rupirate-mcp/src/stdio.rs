//! The stdio transport: newline-delimited JSON-RPC over a pipe.
//!
//! This is how desktop and editor clients launch a local server:
//! the client spawns your application with `mcp:serve`, writes one
//! JSON message per line to its stdin, and reads responses from
//! stdout. Nothing else may write to stdout while serving; log to
//! stderr or a file.
//!
//! The caller is the local user who launched the process, so the
//! principal carries the server's stdio scopes (every scope by
//! default, narrowable). Lines are bounded by the message limit:
//! an over-long line is answered with an error and discarded up
//! to the next newline, never buffered without bound.

use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

use crate::error::McpError;
use crate::server::{ConnectionState, McpServer};

/// Serves one server over stdio-like streams.
pub struct StdioTransport {
    server: Arc<McpServer>,
}

impl StdioTransport {
    pub fn new(server: Arc<McpServer>) -> Self {
        Self { server }
    }

    /// Serve until the input closes. Generic over the streams so
    /// tests can drive it over an in-memory pipe, exactly as a
    /// client would over a process pipe.
    pub async fn serve<R, W>(&self, reader: R, mut writer: W) -> Result<(), McpError>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let principal = self.server.stdio_principal();
        let mut state = ConnectionState::default();
        let mut lines = BufReader::new(reader);
        let max = self.server.limits_ref().max_message_bytes;

        loop {
            let line = match read_bounded_line(&mut lines, max).await? {
                Line::Eof => break,
                Line::TooLong => {
                    write_message(
                        &mut writer,
                        &serde_json::json!({
                            "jsonrpc": "2.0",
                            "id": null,
                            "error": {"code": -32600, "message": "Message exceeds the size limit."},
                        }),
                    )
                    .await?;
                    continue;
                }
                Line::Bytes(bytes) => bytes,
            };
            let trimmed = trim_ascii(&line);
            if trimmed.is_empty() {
                continue;
            }
            if let Some(response) = self
                .server
                .handle_message(trimmed, &principal, "stdio", &mut state)
                .await
            {
                write_message(&mut writer, &response).await?;
            }
        }
        writer
            .flush()
            .await
            .map_err(|error| McpError::internal(format!("stdio flush failed: {error}")))?;
        Ok(())
    }

    /// Serve on the process stdin and stdout. This is what the
    /// `mcp:serve` command runs.
    pub async fn serve_stdio(&self) -> Result<(), McpError> {
        self.serve(tokio::io::stdin(), tokio::io::stdout()).await
    }
}

enum Line {
    Eof,
    TooLong,
    Bytes(Vec<u8>),
}

/// Read one line, refusing to buffer past `max` bytes. An
/// over-long line is consumed to its newline and reported.
async fn read_bounded_line<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    max: usize,
) -> Result<Line, McpError> {
    let mut buffer = Vec::new();
    let mut too_long = false;
    loop {
        let chunk = reader
            .fill_buf()
            .await
            .map_err(|error| McpError::internal(format!("stdio read failed: {error}")))?;
        if chunk.is_empty() {
            if buffer.is_empty() && !too_long {
                return Ok(Line::Eof);
            }
            return Ok(if too_long {
                Line::TooLong
            } else {
                Line::Bytes(buffer)
            });
        }
        let newline = chunk.iter().position(|byte| *byte == b'\n');
        let take = newline.map(|index| index + 1).unwrap_or(chunk.len());
        if !too_long {
            if buffer.len() + take > max + 1 {
                too_long = true;
                buffer.clear();
            } else {
                buffer.extend_from_slice(&chunk[..take]);
            }
        }
        reader.consume(take);
        if newline.is_some() {
            return Ok(if too_long {
                Line::TooLong
            } else {
                Line::Bytes(buffer)
            });
        }
    }
}

async fn write_message<W: AsyncWrite + Unpin>(
    writer: &mut W,
    message: &serde_json::Value,
) -> Result<(), McpError> {
    let mut line = serde_json::to_vec(message)
        .map_err(|error| McpError::internal(format!("stdio encode failed: {error}")))?;
    line.push(b'\n');
    writer
        .write_all(&line)
        .await
        .map_err(|error| McpError::internal(format!("stdio write failed: {error}")))?;
    writer
        .flush()
        .await
        .map_err(|error| McpError::internal(format!("stdio flush failed: {error}")))?;
    Ok(())
}

fn trim_ascii(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let end = bytes
        .iter()
        .rposition(|byte| !byte.is_ascii_whitespace())
        .map(|index| index + 1)
        .unwrap_or(0);
    if start >= end {
        &[]
    } else {
        &bytes[start..end]
    }
}
