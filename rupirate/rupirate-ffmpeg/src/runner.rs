//! Running the binaries. One place owns spawning, timeouts, output
//! caps, and stderr scrubbing, so every job type gets the same
//! bounds.
//!
//! The binary is executed directly with an argument vector. There
//! is no shell anywhere in this package, so no argument can be
//! reinterpreted as shell syntax. Stdin is closed, stdout and
//! stderr are drained on threads with hard caps, and the child is
//! killed when the timeout or the output-size cap is crossed.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::error::{FfmpegError, Result};
use crate::paths::tree_size;

/// How much stdout a job may produce before it is treated as
/// malformed. FFprobe JSON for a normal file is a few kilobytes;
/// progress lines are small. Anything past this is hostile or
/// broken.
pub(crate) const MAX_STDOUT_BYTES: usize = 4 * 1024 * 1024;

/// How much stderr is kept for error messages: the tail, since the
/// actual failure is at the end.
const MAX_STDERR_TAIL: usize = 8192;

/// One progress update from a running transcode, parsed from
/// FFmpeg's `-progress` output.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    /// Seconds of media written so far.
    pub out_time_seconds: f64,
    /// Frames written so far.
    pub frame: u64,
    /// Current encoding speed in frames per second, when reported.
    pub fps: Option<f64>,
    /// Current bitrate in kilobits per second, when reported.
    pub bitrate_kbps: Option<f64>,
    /// Bytes written so far, when reported.
    pub total_size_bytes: Option<u64>,
    /// Encoding speed as a multiple of real time (`2.0` is twice
    /// real time), when reported.
    pub speed: Option<f64>,
    /// True on the final update, after the last frame.
    pub finished: bool,
}

pub(crate) struct RunSpec<'a> {
    pub program: &'static str,
    pub binary: &'a str,
    pub args: Vec<String>,
    pub timeout: Duration,
    /// File or directory whose size is capped while the job runs.
    pub capped_output: Option<&'a Path>,
    pub max_output_bytes: u64,
    /// Strings scrubbed from stderr before it reaches an error.
    pub secrets: Vec<String>,
}

pub(crate) struct RunOutput {
    pub stdout: Vec<u8>,
}

enum StdoutEvent {
    Line(String),
    Overflow,
}

pub(crate) fn run(
    spec: RunSpec<'_>,
    mut progress: Option<&mut dyn FnMut(Progress)>,
) -> Result<RunOutput> {
    let mut command = Command::new(spec.binary);
    command
        .args(&spec.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound => FfmpegError::BinaryNotFound {
            binary: spec.binary.to_string(),
        },
        std::io::ErrorKind::PermissionDenied => FfmpegError::BinaryNotExecutable {
            binary: spec.binary.to_string(),
        },
        _ => FfmpegError::io("spawning the media binary", &error),
    })?;

    let (stdout_tx, stdout_rx) = mpsc::channel::<StdoutEvent>();
    let stdout_thread = child.stdout.take().map(|stdout| {
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut total = 0usize;
            let mut line: Vec<u8> = Vec::new();
            // Read in bounded chunks: a single line with no newline
            // must not buffer without limit before the cap applies.
            loop {
                match reader.fill_buf() {
                    Ok([]) => break,
                    Ok(chunk) => {
                        total = total.saturating_add(chunk.len());
                        if total > MAX_STDOUT_BYTES {
                            let _ = stdout_tx.send(StdoutEvent::Overflow);
                            break;
                        }
                        let chunk = chunk.to_vec();
                        let consumed = chunk.len();
                        reader.consume(consumed);
                        line.extend_from_slice(&chunk);
                        while let Some(position) = line.iter().position(|byte| *byte == b'\n') {
                            let rest = line.split_off(position + 1);
                            let complete = String::from_utf8_lossy(&line).into_owned();
                            line = rest;
                            if stdout_tx.send(StdoutEvent::Line(complete)).is_err() {
                                return;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            if !line.is_empty() {
                let _ = stdout_tx.send(StdoutEvent::Line(
                    String::from_utf8_lossy(&line).into_owned(),
                ));
            }
        })
    });

    let stderr_thread = child.stderr.take().map(|stderr| {
        std::thread::spawn(move || {
            let mut reader = stderr;
            let mut tail: Vec<u8> = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => {
                        tail.extend_from_slice(&buffer[..read]);
                        if tail.len() > MAX_STDERR_TAIL * 2 {
                            let keep_from = tail.len() - MAX_STDERR_TAIL;
                            tail.drain(..keep_from);
                        }
                    }
                    Err(_) => break,
                }
            }
            if tail.len() > MAX_STDERR_TAIL {
                let keep_from = tail.len() - MAX_STDERR_TAIL;
                tail.drain(..keep_from);
            }
            tail
        })
    });

    let deadline = Instant::now()
        .checked_add(spec.timeout)
        .unwrap_or_else(Instant::now);
    let mut stdout_bytes: Vec<u8> = Vec::new();
    let mut progress_state = ProgressState::default();
    let mut overflow = false;

    let status = loop {
        // Drain whatever stdout has arrived, feeding progress
        // callbacks and keeping the bytes for probe parsing.
        loop {
            match stdout_rx.try_recv() {
                Ok(StdoutEvent::Line(line)) => {
                    stdout_bytes.extend_from_slice(line.as_bytes());
                    if let Some(callback) = progress.as_deref_mut() {
                        if let Some(update) = progress_state.feed(&line) {
                            // A panicking callback must not orphan
                            // the running FFmpeg process.
                            let result =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    callback(update)
                                }));
                            if let Err(payload) = result {
                                kill(&mut child);
                                std::panic::resume_unwind(payload);
                            }
                        }
                    }
                }
                Ok(StdoutEvent::Overflow) => overflow = true,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }
        if overflow {
            kill(&mut child);
            let _ = join_threads(stdout_thread, stderr_thread);
            return Err(FfmpegError::MalformedProbeOutput);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) => {
                kill(&mut child);
                let _ = join_threads(stdout_thread, stderr_thread);
                return Err(FfmpegError::io("waiting for the media binary", &error));
            }
        }
        if Instant::now() >= deadline {
            kill(&mut child);
            let _ = join_threads(stdout_thread, stderr_thread);
            return Err(FfmpegError::Timeout {
                seconds: spec.timeout.as_secs(),
            });
        }
        if let Some(output) = spec.capped_output {
            if tree_size(output, 100_000) > spec.max_output_bytes {
                kill(&mut child);
                let _ = join_threads(stdout_thread, stderr_thread);
                return Err(FfmpegError::OutputTooLarge {
                    limit_bytes: spec.max_output_bytes,
                });
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    };

    // The child exited; kill any grandchildren still holding the
    // pipes, then collect the rest of stdout and the stderr tail.
    kill(&mut child);
    let stderr_tail = join_threads(stdout_thread, stderr_thread);
    loop {
        match stdout_rx.try_recv() {
            Ok(StdoutEvent::Line(line)) => {
                stdout_bytes.extend_from_slice(line.as_bytes());
                if let Some(callback) = progress.as_deref_mut() {
                    if let Some(update) = progress_state.feed(&line) {
                        callback(update);
                    }
                }
            }
            Ok(StdoutEvent::Overflow) => overflow = true,
            Err(_) => break,
        }
    }
    if overflow {
        return Err(FfmpegError::MalformedProbeOutput);
    }

    // A fast job can finish between cap polls; the final size is
    // checked too, so the cap is a guarantee, not a sampling race.
    if let Some(output) = spec.capped_output {
        if tree_size(output, 100_000) > spec.max_output_bytes {
            return Err(FfmpegError::OutputTooLarge {
                limit_bytes: spec.max_output_bytes,
            });
        }
    }
    if !status.success() {
        return Err(FfmpegError::Failed {
            program: spec.program,
            exit_code: status.code(),
            stderr_tail: scrub_stderr(&stderr_tail, &spec.secrets),
        });
    }
    Ok(RunOutput {
        stdout: stdout_bytes,
    })
}

fn kill(child: &mut Child) {
    // Kill the whole process group: grandchildren holding the pipes
    // would otherwise block the reader-thread joins forever.
    #[cfg(unix)]
    {
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        if unsafe { kill(-(child.id() as i32), 9) } == 0 {
            let _ = child.wait();
            return;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn join_threads(
    stdout_thread: Option<std::thread::JoinHandle<()>>,
    stderr_thread: Option<std::thread::JoinHandle<Vec<u8>>>,
) -> Vec<u8> {
    if let Some(thread) = stdout_thread {
        let _ = thread.join();
    }
    stderr_thread
        .and_then(|thread| thread.join().ok())
        .unwrap_or_default()
}

/// Turn raw stderr into text safe for an error message: secrets
/// replaced, control characters stripped, whitespace collapsed, and
/// the result capped. FFmpeg echoes the input URL on failure, and a
/// signed URL must not end up in a log through this error.
fn scrub_stderr(raw: &[u8], secrets: &[String]) -> String {
    let mut text = String::from_utf8_lossy(raw).into_owned();
    for secret in secrets {
        if !secret.is_empty() {
            text = text.replace(secret.as_str(), "[redacted]");
        }
    }
    let cleaned: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut capped: String = collapsed.chars().take(1000).collect();
    if collapsed.chars().count() > 1000 {
        capped.push_str("...");
    }
    capped
}

/// Accumulates `-progress` key=value lines into [`Progress`]
/// updates. A block ends at its `progress=` line.
#[derive(Default)]
struct ProgressState {
    current: Progress,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            out_time_seconds: 0.0,
            frame: 0,
            fps: None,
            bitrate_kbps: None,
            total_size_bytes: None,
            speed: None,
            finished: false,
        }
    }
}

impl ProgressState {
    fn feed(&mut self, line: &str) -> Option<Progress> {
        let (key, value) = line.trim().split_once('=')?;
        let value = value.trim();
        match key {
            "frame" => self.current.frame = value.parse().unwrap_or(0),
            "fps" => self.current.fps = parse_finite(value),
            "bitrate" => {
                self.current.bitrate_kbps = parse_finite(value.trim_end_matches("kbits/s").trim());
            }
            "total_size" => self.current.total_size_bytes = value.parse().ok(),
            "out_time_us" => {
                if let Ok(micros) = value.parse::<i64>() {
                    self.current.out_time_seconds = (micros.max(0) as f64) / 1_000_000.0;
                }
            }
            "speed" => {
                self.current.speed = parse_finite(value.trim_end_matches('x').trim());
            }
            "progress" => {
                self.current.finished = value == "end";
                let update = self.current;
                if update.finished {
                    self.current = Progress::default();
                }
                return Some(update);
            }
            _ => {}
        }
        None
    }
}

fn parse_finite(value: &str) -> Option<f64> {
    value.parse::<f64>().ok().filter(|v| v.is_finite())
}
