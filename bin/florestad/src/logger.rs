// SPDX-License-Identifier: MIT OR Apache-2.0

//! Set up logging through a [`tracing`](https://docs.rs/tracing) subscriber.
//!
//! This module configures [`tracing_subscriber`](https://docs.rs/tracing_subscriber) with up to two output layers:
//! - **stdout** – human-friendly, ANSI-coloured when attached to a real TTY.
//! - **file** – plain-text, appended via a non-blocking writer to the path
//!   [`resolve_log_file`] picks. File logging is on by default, writing to
//!   [`LOG_FILE`] inside the net-specific `data_dir`.
//!
//! The active log level is controlled (in descending priority) by:
//! 1. The `RUST_LOG` environment variable.
//! 2. The `--debug` flag (`debug` level) or its absence (`info` level).
//!
//! When the `tokio-console` feature is enabled, the registry also enables
//! `tokio=trace` and `runtime=trace` so that `tokio-console` can connect,
//! while the human-facing layers stay quiet through their own per-layer filters.

use core::fmt;
use std::fs;
use std::io;
use std::io::Read;
use std::io::Seek;
use std::io::SeekFrom;
use std::path::Path;
use std::path::PathBuf;

use jiff::ZonedDateTime;
use tracing::Level;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::Layer;
use tracing_subscriber::fmt::FmtContext;
use tracing_subscriber::fmt::FormatEvent;
use tracing_subscriber::fmt::FormatFields;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::layer;
use tracing_subscriber::fmt::time::FormatTime;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt;

/// The file which logging events are written to.
pub(crate) const LOG_FILE: &str = "debug.log";

/// How many bytes from the end of the log file [`shrink_log_file`] keeps, matching Core.
pub(crate) const RECENT_LOG_HISTORY_SIZE: u64 = 10_000_000;

/// The string used to format the timestamp, via [`LocalTimer`].
///
/// Format: `YYYY-MM-DD HH:mm:ss`
pub(crate) const TIMESTAMP_FORMAT: &str = "%Y-%m-%d %H:%M:%S";

/// The string used to format the timestamp when
/// the log level [`Level::DEBUG`] or higher, via [`LocalTimer`].
///
/// Format: `YYYY-MM-DD HH:mm:ss.sss`
pub(crate) const TIMESTAMP_FORMAT_DEBUG: &str = "%Y-%m-%d %H:%M:%S%.3f";

/// Colored `ERROR` in bright red.
pub(crate) const COLORED_ERROR: &str = "\x1b[0;31mERROR\x1b[0m";

/// Colored `WARN` in bright yellow
pub(crate) const COLORED_WARN: &str = "\x1b[0;33m WARN\x1b[0m";

/// Colored `INFO` in dim green.
pub(crate) const COLORED_INFO: &str = "\x1b[0;32m INFO\x1b[0m";

/// Colored `DEBUG` in dim blue.
pub(crate) const COLORED_DEBUG: &str = "\x1b[0;34mDEBUG\x1b[0m";

/// Colored `TRACE` in dim magenta.
pub(crate) const COLORED_TRACE: &str = "\x1b[0;35mTRACE\x1b[0m";

/// A [`FormatTime`] implementation that renders the local time with `jiff`.
struct LocalTimer {
    format: &'static str,
}

impl LocalTimer {
    fn new(format: &'static str) -> Self {
        Self { format }
    }
}

impl FormatTime for LocalTimer {
    fn format_time(&self, w: &mut Writer<'_>) -> fmt::Result {
        write!(w, "{}", ZonedDateTime::now().strftime(self.format))
    }
}

/// A custom [`FormatEvent`] implementation for [`tracing-subscriber`]'s `fmt` layer.
///
/// Formats log events as:
/// ```text
/// YYYY-MM-DD HH:MM:SS LEVEL target: message
/// ```
///
/// ## Target shortening
///
/// At `INFO` level and above, well-known `floresta_*` crate prefixes are
/// replaced with short aliases for readability:
///
/// | Module Path Prefix         | Alias        |
/// |----------------------------|--------------|
/// | `florestad`                | `florestad`  |
/// | `floresta_chain`           | `chain`      |
/// | `floresta_common`          | `common`     |
/// | `floresta_electrum`        | `electrum`   |
/// | `floresta_compact_filters` | `filters`    |
/// | `floresta_mempool`         | `mempool`    |
/// | `floresta_node`            | `node`       |
/// | `floresta_rpc`             | `rpc`        |
/// | `floresta_watch_only`      | `watch_only` |
/// | `floresta_wire`            | `wire`       |
///
/// When the log level is `DEBUG` and below, the full module path is preserved.
///
/// ## ANSI colors
///
/// When writing to an interactive terminal, log levels are colorized.
/// Colors are suppressed when writing to a file.
///
/// [`tracing-subscriber`]: https://crates.io/crates/tracing-subscriber
pub struct ShortTargetFormatter {
    timer: LocalTimer,
}

impl Default for ShortTargetFormatter {
    fn default() -> Self {
        Self {
            timer: LocalTimer::new(TIMESTAMP_FORMAT),
        }
    }
}

impl ShortTargetFormatter {
    /// Create a new [`ShortTargetFormatter`].
    ///
    /// If `debug` is `true`, it will also log milliseconds.
    pub fn new(debug: bool) -> Self {
        let fmt = if debug {
            TIMESTAMP_FORMAT_DEBUG
        } else {
            TIMESTAMP_FORMAT
        };
        Self {
            timer: LocalTimer::new(fmt),
        }
    }

    /// Maps a full module path to a short human-friendly alias.
    ///
    /// Returns the original target unchanged if no alias is defined for it.
    fn short_target(target: &str) -> &str {
        if target.starts_with("florestad") {
            "florestad"
        } else if target.starts_with("floresta_chain") {
            "chain"
        } else if target.starts_with("floresta_common") {
            "common"
        } else if target.starts_with("floresta_electrum") {
            "electrum"
        } else if target.starts_with("floresta_compact_filters") {
            "compact_filters"
        } else if target.starts_with("floresta_mempool") {
            "mempool"
        } else if target.starts_with("floresta_node") {
            "node"
        } else if target.starts_with("floresta_rpc") {
            "rpc"
        } else if target.starts_with("floresta_watch_only") {
            "watch_only"
        } else if target.starts_with("floresta_wire") {
            "wire"
        } else {
            target
        }
    }
}

impl<S, N> FormatEvent<S, N> for ShortTargetFormatter
where
    S: tracing::Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &tracing::Event<'_>,
    ) -> fmt::Result {
        // Check if the `Writer` has support for ANSI escape codes.
        let writer_supports_ansi_escaping = writer.has_ansi_escapes();

        // Get the event's metadata.
        let event_metadata = event.metadata();

        // Timestamp (ANSI colored if the TTY supports it).
        if writer_supports_ansi_escaping {
            write!(writer, "\x1b[2m")?;
        }
        self.timer.format_time(&mut writer)?;
        if writer_supports_ansi_escaping {
            write!(writer, "\x1b[0m ")?;
        } else {
            write!(writer, " ")?;
        }

        // Level (ANSI colored if the TTY supports it).
        if writer_supports_ansi_escaping {
            let colored_level = match *event_metadata.level() {
                Level::ERROR => COLORED_ERROR,
                Level::WARN => COLORED_WARN,
                Level::INFO => COLORED_INFO,
                Level::DEBUG => COLORED_DEBUG,
                Level::TRACE => COLORED_TRACE,
            };
            write!(writer, "{} ", colored_level)?;
        } else {
            write!(writer, "{:>5} ", event_metadata.level())?;
        }

        // Target (ANSI colored if the TTY supports it).
        let target = if tracing::enabled!(Level::DEBUG) {
            event_metadata.target()
        } else {
            Self::short_target(event_metadata.target())
        };
        if writer_supports_ansi_escaping {
            write!(writer, "\x1b[2m{}\x1b[0m: ", target)?;
        } else {
            write!(writer, "{}: ", target)?;
        }

        // Log Message and Fields.
        ctx.format_fields(writer.by_ref(), event)?;
        writeln!(writer)
    }
}

/// Resolves the log file path from the CLI flags, mirroring Bitcoin Core.
///
/// File logging is on by default. `--no-log-file` turns it off and wins over any
/// path that was also passed. `--log-file=<file>` overrides the default
/// [`LOG_FILE`] name: absolute paths are used as given, while relative ones are
/// prefixed by `datadir`, which is already net-specific.
///
/// Returns `None` when file logging is disabled.
pub(crate) fn resolve_log_file(
    no_log_file: bool,
    log_file: Option<impl AsRef<Path>>,
    datadir: impl AsRef<Path>,
) -> Option<PathBuf> {
    if no_log_file {
        return None;
    }

    let path = log_file
        .as_ref()
        .map(AsRef::as_ref)
        .unwrap_or(Path::new(LOG_FILE));

    // Like Core, absolute paths are taken as given; relative ones are joined
    // onto the datadir.
    if path.is_absolute() {
        Some(path.to_path_buf())
    } else {
        Some(datadir.as_ref().join(path))
    }
}

/// Trims the file at `path` down to its last `keep` bytes, once it has grown
/// more than 10% past that, like Core's `-shrinkdebugfile`.
///
/// Unlike Core, the cut moves forward to the next line break, so the file
/// doesn't start with half a line. Missing files and special files such as
/// `/dev/null` are left alone.
pub(crate) fn shrink_log_file(path: &Path, keep: u64) -> io::Result<()> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };

    let len = metadata.len();
    // Core's threshold rounds down, so it is floored at `keep` to stay valid for
    // values that aren't a multiple of 10.
    if !metadata.is_file() || len <= (keep / 10 * 11).max(keep) {
        return Ok(());
    }

    rewrite_with_tail(path, len, keep)
}

/// Rewrites the file at `path`, which was `len` bytes long when its size was
/// checked, with its last `keep` bytes, starting on a whole line.
fn rewrite_with_tail(path: &Path, len: u64, keep: u64) -> io::Result<()> {
    // Read one byte before the tail too, so a cut that already sits on a line
    // boundary keeps its first line.
    let mut file = fs::File::open(path)?;
    file.seek(SeekFrom::Start(len - keep - 1))?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail)?;

    // The file shrank since its size was checked, so something else is
    // changing it. Leave it alone.
    if tail.len() as u64 <= keep {
        return Ok(());
    }

    // Start after the first line break. If there is none, or nothing follows
    // it, the last line is longer than `keep`, so keep its end rather than
    // emptying the file.
    let start = match tail.iter().position(|&b| b == b'\n') {
        Some(i) if i + 1 < tail.len() => i + 1,
        _ => 1,
    };
    fs::write(path, &tail[start..])
}

/// Initialises the global [`tracing`] subscriber for the application.
///
/// Depending on the flags provided, the subscriber can write to stdout, a log
/// file, both, or neither. The two layers are independent and may be enabled in
/// any combination at runtime.
///
/// # Arguments
///
/// * `log_file` – Full path of the file log output is appended to, as resolved
///   by [`resolve_log_file`]. `None` disables file logging. The parent
///   directory must already exist.
/// * `shrink` – Trim `log_file` with [`shrink_log_file`] before appending to
///   it. A failed trim doesn't stop the node; it is logged as a warning.
/// * `log_to_stdout` – Emit log output to stdout.
/// * `debug` – Set the default log level to `debug`. When `false` the
///   level defaults to `info`. In both cases `RUST_LOG` overrides the default.
///
/// # Returns
///
/// Returns `Ok(Some(guard))` when file logging is active. The [`WorkerGuard`]
/// must be kept alive for the duration of the program; dropping it flushes and
/// shuts down the non-blocking file-writer thread. Returns `Ok(None)` when file
/// logging is disabled.
///
/// # Errors
///
/// Returns [`io::Error`] if `log_file` is `Some` and the path cannot be created
/// or opened for appending.
///
/// # Panics
///
/// Panics if a global [`tracing`] subscriber has already been
/// installed (e.g. if this function is called more than once).
pub fn start_logger(
    log_file: Option<impl AsRef<Path>>,
    shrink: bool,
    log_to_stdout: bool,
    log_level: Level,
) -> Result<Option<WorkerGuard>, io::Error> {
    let is_debug = log_level >= Level::DEBUG;
    let make_filter = || {
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(log_level.to_string()))
    };

    // Formatter for events destined to `stdout`.
    let ansi_tty = io::IsTerminal::is_terminal(&io::stdout());
    let fmt_layer_stdout = log_to_stdout.then(|| {
        layer()
            .with_writer(io::stdout)
            .with_ansi(ansi_tty)
            .event_format(ShortTargetFormatter::new(is_debug))
            .with_filter(make_filter())
    });

    // Formatter for events destined to the log file.
    let mut guard = None;
    let mut shrink_error = None;
    let fmt_layer_logfile = match log_file.as_ref().map(AsRef::as_ref) {
        None => None,
        Some(path) => {
            // Trimmed before the file is opened for appending. The subscriber isn't
            // up yet, so any error is held and logged once it is.
            if shrink {
                shrink_error = shrink_log_file(path, RECENT_LOG_HISTORY_SIZE)
                    .err()
                    .map(|e| format!("Could not shrink log file {}: {e}", path.display()));
            }

            // Opened before installing the subscriber, so an unusable path fails here.
            let file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?;

            let (non_blocking, file_guard) = tracing_appender::non_blocking(file);
            guard = Some(file_guard);
            Some(
                layer()
                    .with_writer(non_blocking)
                    .with_ansi(false)
                    .event_format(ShortTargetFormatter::new(is_debug))
                    .with_filter(make_filter()),
            )
        }
    };

    let registry = tracing_subscriber::registry()
        .with(fmt_layer_stdout)
        .with(fmt_layer_logfile);

    #[cfg(feature = "tokio-console")]
    // Spawns the tokio-console gRPC server on a dedicated background thread
    // with its own runtime.
    let registry = registry.with(console_subscriber::spawn());

    registry.init();

    if let Some(error) = shrink_error {
        tracing::warn!("{error}");
    }

    Ok(guard)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::path::PathBuf;

    use super::LOG_FILE;
    use super::resolve_log_file;
    use super::rewrite_with_tail;
    use super::shrink_log_file;

    /// Writes `count` lines of 10 bytes each (`line 0000\n`, ...) to a fresh
    /// file named `name` in the temp dir, and returns its path and contents.
    fn write_lines(name: &str, count: usize) -> (PathBuf, String) {
        let path = std::env::temp_dir().join(format!("florestad-{}-{name}", std::process::id()));
        let contents: String = (0..count).map(|i| format!("line {i:04}\n")).collect();
        std::fs::write(&path, &contents).unwrap();
        (path, contents)
    }

    /// A file past the threshold keeps only its last whole lines.
    #[test]
    fn shrink_log_file_keeps_the_last_whole_lines() {
        let (path, contents) = write_lines("shrink-mid-line.log", 20);

        // 95 bytes lands mid-line, so the partial line at the cut is dropped.
        shrink_log_file(&path, 95).unwrap();
        let shrunk = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        assert_eq!(shrunk, contents[110..]);
    }

    /// A cut that already sits on a line boundary keeps that line.
    #[test]
    fn shrink_log_file_keeps_a_line_starting_at_the_cut() {
        let (path, contents) = write_lines("shrink-boundary.log", 20);

        shrink_log_file(&path, 100).unwrap();
        let shrunk = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        assert_eq!(shrunk, contents[100..]);
    }

    /// Up to 10% past `keep`, the file is left as it is.
    #[test]
    fn shrink_log_file_leaves_small_files_alone() {
        let (path, contents) = write_lines("shrink-small.log", 11);

        shrink_log_file(&path, 100).unwrap();
        let unchanged = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        assert_eq!(unchanged, contents);
    }

    /// A file no bigger than `keep` is left alone even when rounding puts 10%
    /// past `keep` below `keep` itself.
    #[test]
    fn shrink_log_file_leaves_files_under_keep_alone() {
        let path = std::env::temp_dir().join(format!(
            "florestad-{}-shrink-rounding.log",
            std::process::id()
        ));
        std::fs::write(&path, "twelve bytes").unwrap();

        // `19 / 10 * 11` is 11, below the 12-byte file.
        shrink_log_file(&path, 19).unwrap();
        let unchanged = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        assert_eq!(unchanged, "twelve bytes");
    }

    /// A log file that doesn't exist yet isn't an error, and isn't created.
    #[test]
    fn shrink_log_file_ignores_a_missing_file() {
        let path = std::env::temp_dir().join(format!(
            "florestad-{}-shrink-missing.log",
            std::process::id()
        ));

        shrink_log_file(&path, 100).unwrap();

        assert!(!path.exists());
    }

    /// A file truncated after its size was checked is left alone, whether the
    /// read comes back empty or short.
    #[test]
    fn shrink_log_file_leaves_a_file_that_shrank_alone() {
        let (path, contents) = write_lines("shrink-truncated.log", 15);

        // Checked at 300 bytes, now 150: the seek lands past the end.
        rewrite_with_tail(&path, 300, 100).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);

        // Checked at 230 bytes, now 150: only the last 21 bytes are read.
        rewrite_with_tail(&path, 230, 100).unwrap();
        let unchanged = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();

        assert_eq!(unchanged, contents);
    }

    /// A last line longer than `keep` keeps its end, whether or not it ends in
    /// a line break, instead of leaving the file empty.
    #[test]
    fn shrink_log_file_keeps_the_end_of_a_long_last_line() {
        for (name, contents) in [
            (
                "shrink-long-line-newline.log",
                format!("{}\n", "a".repeat(199)),
            ),
            ("shrink-long-line.log", "a".repeat(200)),
        ] {
            let path =
                std::env::temp_dir().join(format!("florestad-{}-{name}", std::process::id()));
            std::fs::write(&path, &contents).unwrap();

            shrink_log_file(&path, 100).unwrap();
            let shrunk = std::fs::read_to_string(&path).unwrap();
            std::fs::remove_file(&path).unwrap();

            assert_eq!(shrunk, contents[100..], "{name}");
        }
    }

    /// With no flags, we log to [`LOG_FILE`] inside the datadir.
    #[test]
    fn resolve_log_file_defaults_to_datadir() {
        let resolved = resolve_log_file(false, None::<&Path>, "/home/user/.floresta");

        assert_eq!(
            resolved,
            Some(PathBuf::from("/home/user/.floresta").join(LOG_FILE))
        );
    }

    /// The datadir is already net-specific, so the default lands under it.
    #[test]
    fn resolve_log_file_uses_the_net_specific_datadir() {
        let resolved = resolve_log_file(false, None::<&Path>, "/home/user/.floresta/signet");

        assert_eq!(
            resolved,
            Some(PathBuf::from("/home/user/.floresta/signet/debug.log"))
        );
    }

    /// Relative paths are prefixed by the datadir, like Core.
    #[test]
    fn resolve_log_file_joins_relative_paths_onto_the_datadir() {
        let resolved = resolve_log_file(false, Some("logs/node.log"), "/home/user/.floresta");

        assert_eq!(
            resolved,
            Some(PathBuf::from("/home/user/.floresta/logs/node.log"))
        );
    }

    /// Absolute paths are taken as given, ignoring the datadir.
    #[test]
    fn resolve_log_file_keeps_absolute_paths_untouched() {
        let resolved = resolve_log_file(
            false,
            Some("/var/log/florestad.log"),
            "/home/user/.floresta",
        );

        assert_eq!(resolved, Some(PathBuf::from("/var/log/florestad.log")));
    }

    /// `--no-log-file` disables file logging.
    #[test]
    fn resolve_log_file_returns_none_when_disabled() {
        let resolved = resolve_log_file(true, None::<&Path>, "/home/user/.floresta");

        assert_eq!(resolved, None);
    }

    /// `--no-log-file` wins when a path was passed too.
    #[test]
    fn resolve_log_file_disabled_overrides_a_supplied_path() {
        let resolved =
            resolve_log_file(true, Some("/var/log/florestad.log"), "/home/user/.floresta");

        assert_eq!(resolved, None);
    }
}
