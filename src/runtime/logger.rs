use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tracing_subscriber::fmt::writer::MakeWriter;
use tracing_subscriber::{EnvFilter, Layer, Registry, fmt, prelude::*};

use crate::support::fs;
use crate::support::redaction::redact_message;
use crate::support::validation::{MAX_TARGET_TOKEN_LENGTH, trim_and_validate_token_with_max_len};

/// Bytes of one process-log line held before redaction. A longer line is
/// redacted up to this cap and the rest of that line is dropped: writing the
/// tail after the key has already been consumed would leak the part of a
/// secret that no longer sits next to `password=`.
const MAX_PENDING_LOG_LINE_BYTES: usize = 64 * 1024;

/// Active server log kept from the previous process. On the next open, a
/// larger file is renamed to `<name>.1` so one run cannot make every later
/// start append to an ever-growing file. One previous generation is kept.
const MAX_LOG_FILE_BYTES: u64 = 10 * 1024 * 1024;

/// The five log verbosities `obsctl` accepts on `--log-level` and `RUST_LOG`.
///
/// Parsing once into this enum means the rest of the program carries a proof
/// that the level is valid, instead of passing a `String` around and re-parsing
/// it (with a silent fallback) at every use site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFilterLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl LogFilterLevel {
    /// The canonical lowercase spelling, which is also a valid `EnvFilter`
    /// directive.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }
}

impl std::str::FromStr for LogFilterLevel {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let level = trim_and_validate_token_with_max_len(value, MAX_TARGET_TOKEN_LENGTH)
            .map_err(|error| format!("log level {error}"))?
            .to_ascii_lowercase();
        match level.as_str() {
            "trace" => Ok(Self::Trace),
            "debug" => Ok(Self::Debug),
            "info" => Ok(Self::Info),
            "warn" => Ok(Self::Warn),
            "error" => Ok(Self::Error),
            _ => Err("log level must be one of trace, debug, info, warn, error".to_string()),
        }
    }
}

pub fn default_log_path() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|d| d.data_local_dir().join("obsctl/obsctl.log"))
}

/// Initialize tracing for server mode.
///
/// Writes to stderr (human-readable) and, when `log_file` opens, to that file
/// too.
pub fn init_server(level: LogFilterLevel, log_file: Option<PathBuf>) {
    // Open the log file first but hold any error until after `try_init`: a
    // `warn!` emitted before a subscriber exists is silently dropped.
    let mut open_error = None;
    let mut group_writable_log_dir = None;
    let file = log_file.and_then(|path| match open_server_log(&path) {
        Ok(file) => {
            group_writable_log_dir = path.parent().and_then(|parent| {
                matches!(
                    fs::ensure_dir_trust(parent, fs::DirTrust::NoForeignWrite),
                    Ok(fs::DirTrustOk::GroupWritable)
                )
                .then(|| parent.to_path_buf())
            });
            Some(file)
        }
        Err(error) => {
            open_error = Some((path, error));
            None
        }
    });
    let mut layers = vec![redacting_layer(
        io::stderr as fn() -> io::Stderr,
        io::stderr().is_terminal(),
        false,
    )];
    if let Some(file) = file {
        layers.push(redacting_layer(Mutex::new(file), false, true));
    }
    init_registry(level, layers);

    if let Some((path, error)) = open_error {
        tracing::warn!("failed to initialize log file {path:?}: {error}");
    }
    if let Some(path) = group_writable_log_dir {
        tracing::warn!(
            "{}",
            rust_i18n::t!("fs.dir.group_writable", path = path.display())
        );
    }
}

/// Open the server log, rotating it first when the previous process left
/// a file larger than [`MAX_LOG_FILE_BYTES`].
fn open_server_log(path: &Path) -> io::Result<std::fs::File> {
    fs::rotate_regular_file_if_larger(path, MAX_LOG_FILE_BYTES)?;
    fs::open_append_private_no_follow(path)
}

/// Minimal tracing init for CLI/TUI mode (stderr only).
pub fn init_cli(level: LogFilterLevel) {
    init_registry(
        level,
        vec![redacting_layer(
            io::stderr as fn() -> io::Stderr,
            io::stderr().is_terminal(),
            true,
        )],
    );
}

type BoxedLayer = Box<dyn Layer<Registry> + Send + Sync>;

/// The stderr and file layers.
///
/// `ansi` is on only for a terminal. Under systemd, stderr goes to the
/// journal, which would store the colour codes verbatim. `with_target` stays
/// a parameter because server stderr hides the module name and the file layer
/// keeps it.
fn redacting_layer<W>(writer: W, ansi: bool, with_target: bool) -> BoxedLayer
where
    W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
{
    fmt::layer()
        .with_writer(RedactingMakeWriter::new(writer))
        .with_ansi(ansi)
        .with_target(with_target)
        .boxed()
}

/// Buffers one tracing event and redacts each line before it reaches stderr
/// or the log file. The fmt layer builds a fresh writer per event and drops
/// it, so a secret that arrives without a newline still has to be redacted
/// on flush and on drop.
struct RedactingWriter<W: Write> {
    inner: W,
    pending: Vec<u8>,
    discard_until_newline: bool,
}

struct RedactingMakeWriter<M> {
    inner: M,
}

impl<M> RedactingMakeWriter<M> {
    fn new(inner: M) -> Self {
        Self { inner }
    }
}

impl<'a, M> MakeWriter<'a> for RedactingMakeWriter<M>
where
    M: MakeWriter<'a>,
{
    type Writer = RedactingWriter<M::Writer>;

    fn make_writer(&'a self) -> Self::Writer {
        RedactingWriter::new(self.inner.make_writer())
    }

    fn make_writer_for(&'a self, meta: &tracing::Metadata<'_>) -> Self::Writer {
        RedactingWriter::new(self.inner.make_writer_for(meta))
    }
}

impl<W: Write> RedactingWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            pending: Vec::new(),
            discard_until_newline: false,
        }
    }
}

impl<W: Write> RedactingWriter<W> {
    fn emit_pending(&mut self) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let line = std::mem::take(&mut self.pending);
        let (body, newline) = match line.split_last() {
            Some((b'\n', body)) => (body, true),
            _ => (line.as_slice(), false),
        };
        let body = body.strip_suffix(b"\r").unwrap_or(body);
        let text = String::from_utf8_lossy(body);
        self.inner
            .write_all(redact_message(text.as_ref()).as_bytes())?;
        if newline {
            self.inner.write_all(b"\n")?;
        }
        Ok(())
    }
}

impl<W: Write> Write for RedactingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        for &byte in buf {
            if self.discard_until_newline {
                if byte == b'\n' {
                    self.discard_until_newline = false;
                    self.inner.write_all(b"\n")?;
                }
                continue;
            }
            self.pending.push(byte);
            if byte == b'\n' || self.pending.len() >= MAX_PENDING_LOG_LINE_BYTES {
                let overlong = byte != b'\n';
                self.emit_pending()?;
                self.discard_until_newline = overlong;
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.emit_pending()?;
        self.inner.flush()
    }
}

impl<W: Write> Drop for RedactingWriter<W> {
    fn drop(&mut self) {
        // A dropped writer cannot return the io error. Flushing is what
        // redacts a partial line the fmt layer did not finish with a newline.
        let _ = self.flush();
    }
}

/// Build and install the one subscriber: the level filter over `layers`. A
/// second init is a no-op (`try_init` keeps the first).
fn init_registry(level: LogFilterLevel, layers: Vec<BoxedLayer>) {
    let _ = tracing_subscriber::registry()
        .with(layers)
        .with(EnvFilter::new(level.as_str()))
        .try_init();
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::fmt::writer::MakeWriter;

    use super::*;

    #[derive(Clone)]
    struct Capture(Arc<Mutex<Vec<u8>>>);

    struct CaptureWriter(Arc<Mutex<Vec<u8>>>);

    impl Capture {
        fn new() -> Self {
            Self(Arc::new(Mutex::new(Vec::new())))
        }

        fn text(&self) -> String {
            String::from_utf8(self.0.lock().expect("test log buffer").clone())
                .expect("log bytes are utf-8")
        }
    }

    impl Write for CaptureWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("test log buffer").write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.0.lock().expect("test log buffer").flush()
        }
    }

    impl<'a> MakeWriter<'a> for Capture {
        type Writer = CaptureWriter;

        fn make_writer(&'a self) -> Self::Writer {
            CaptureWriter(Arc::clone(&self.0))
        }
    }

    #[test]
    fn log_filter_level_parses_the_five_accepted_spellings() {
        use std::str::FromStr;

        assert_eq!(
            LogFilterLevel::from_str(" TrAcE ").unwrap(),
            LogFilterLevel::Trace
        );
        for level in [
            LogFilterLevel::Trace,
            LogFilterLevel::Debug,
            LogFilterLevel::Info,
            LogFilterLevel::Warn,
            LogFilterLevel::Error,
        ] {
            assert_eq!(LogFilterLevel::from_str(level.as_str()).unwrap(), level);
            assert!(EnvFilter::try_new(level.as_str()).is_ok());
        }
        assert!(LogFilterLevel::from_str("verbose").is_err());
        assert!(LogFilterLevel::from_str(&"trace".repeat(100)).is_err());
    }

    #[test]
    fn open_safe_log_file_creates_regular_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("obsctl.log");

        let file = fs::open_append_private_no_follow(&path).unwrap();
        drop(file);
        assert!(path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn open_safe_log_file_rejects_symlink_path() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.log");
        let link = dir.path().join("link.log");
        let _ = std::fs::File::create(&real).unwrap();
        symlink(&real, &link).unwrap();

        assert!(fs::open_append_private_no_follow(&link).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn open_safe_log_file_sets_private_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("obsctl.log");

        let file = fs::open_append_private_no_follow(&path).unwrap();
        let mode = file.metadata().unwrap().permissions().mode();
        drop(file);
        assert_eq!(mode & 0o777, 0o600);
        assert!(path.exists());
    }

    #[test]
    fn open_safe_log_file_rejects_directory_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested");
        std::fs::create_dir(&path).unwrap();

        assert!(fs::open_append_private_no_follow(&path).is_err());
    }

    #[test]
    fn redacting_layer_hides_a_password_in_a_direct_tracing_line() {
        let capture = Capture::new();
        let layer = redacting_layer(capture.clone(), false, true);
        let subscriber = tracing_subscriber::registry().with(layer);

        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!("connect failed password=hunter2");
        });

        let text = capture.text();
        assert!(
            !text.contains("hunter2"),
            "log layer leaked the secret: {text}"
        );
        assert!(text.contains("[REDACTED]"));
    }

    #[test]
    fn redacting_layer_keeps_a_line_with_no_secret() {
        let capture = Capture::new();
        let layer = redacting_layer(capture.clone(), false, false);
        let subscriber = tracing_subscriber::registry().with(layer);

        tracing::subscriber::with_default(subscriber, || {
            tracing::info!("scene set to Live");
        });

        let text = capture.text();
        assert!(text.contains("scene set to Live"), "{text}");
        assert!(!text.contains("[REDACTED]"));
    }

    #[test]
    fn redacting_writer_redacts_a_partial_line_on_drop() {
        let mut output = Vec::new();
        {
            let mut writer = RedactingWriter::new(&mut output);
            writer.write_all(b"password=hunter2").unwrap();
        }

        let text = String::from_utf8(output).unwrap();
        assert_eq!(text, "password=[REDACTED]");
    }

    #[test]
    fn redacting_writer_drops_the_tail_past_the_line_cap() {
        let mut bytes = b"password=".to_vec();
        bytes.extend(std::iter::repeat_n(b'x', MAX_PENDING_LOG_LINE_BYTES));
        bytes.extend(b"hunter2\n");

        let mut output = Vec::new();
        {
            let mut writer = RedactingWriter::new(&mut output);
            writer.write_all(&bytes).unwrap();
        }

        let text = String::from_utf8(output).unwrap();
        assert_eq!(text, "password=[REDACTED]\n");
        assert!(!text.contains("hunter2"));
    }

    fn write_log_of_len(path: &std::path::Path, prefix: &[u8], len: u64) {
        let mut file = std::fs::File::create(path).unwrap();
        file.write_all(prefix).unwrap();
        file.set_len(len).unwrap();
    }

    fn file_prefix(path: &std::path::Path, len: usize) -> Vec<u8> {
        use std::io::Read;
        let mut file = std::fs::File::open(path).unwrap();
        let mut buf = vec![0; len];
        file.read_exact(&mut buf).unwrap();
        buf
    }

    #[test]
    fn open_server_log_rotates_a_file_over_the_cap_and_starts_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("obsctl.log");
        let previous = dir.path().join("obsctl.log.1");
        std::fs::write(&previous, b"previous-generation").unwrap();
        write_log_of_len(&path, b"active-log", MAX_LOG_FILE_BYTES + 1);

        let mut file = open_server_log(&path).unwrap();
        file.write_all(b"next").unwrap();
        drop(file);

        assert_eq!(file_prefix(&previous, b"active-log".len()), b"active-log");
        assert_eq!(
            std::fs::metadata(&previous).unwrap().len(),
            MAX_LOG_FILE_BYTES + 1
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"next");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn open_server_log_keeps_a_file_exactly_at_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("obsctl.log");
        write_log_of_len(&path, b"keep", MAX_LOG_FILE_BYTES);

        let file = open_server_log(&path).unwrap();
        drop(file);

        assert!(!dir.path().join("obsctl.log.1").exists());
        assert_eq!(file_prefix(&path, b"keep".len()), b"keep");
        assert_eq!(std::fs::metadata(&path).unwrap().len(), MAX_LOG_FILE_BYTES);
    }

    #[test]
    fn open_server_log_appends_when_the_file_is_under_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("obsctl.log");
        std::fs::write(&path, b"kept").unwrap();

        let mut file = open_server_log(&path).unwrap();
        file.write_all(b"+more").unwrap();
        drop(file);

        assert_eq!(std::fs::read(&path).unwrap(), b"kept+more");
        assert!(!dir.path().join("obsctl.log.1").exists());
    }

    #[cfg(unix)]
    #[test]
    fn open_server_log_refuses_a_symlink_without_moving_its_target() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.log");
        let link = dir.path().join("obsctl.log");
        write_log_of_len(&real, b"secret-log", MAX_LOG_FILE_BYTES + 1);
        symlink(&real, &link).unwrap();

        assert!(open_server_log(&link).is_err());
        assert_eq!(
            std::fs::metadata(&real).unwrap().len(),
            MAX_LOG_FILE_BYTES + 1
        );
        assert!(!dir.path().join("obsctl.log.1").exists());
        assert!(!dir.path().join("real.log.1").exists());
    }

    #[cfg(unix)]
    #[test]
    fn open_server_log_rotates_when_the_previous_generation_is_a_hard_link() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("obsctl.log");
        let previous = dir.path().join("obsctl.log.1");
        write_log_of_len(&path, b"active-log", MAX_LOG_FILE_BYTES + 1);
        std::fs::hard_link(&path, &previous).unwrap();

        let mut file = open_server_log(&path).unwrap();
        file.write_all(b"next").unwrap();
        drop(file);

        assert_eq!(file_prefix(&previous, b"active-log".len()), b"active-log");
        assert_eq!(std::fs::read(&path).unwrap(), b"next");
    }

    #[cfg(unix)]
    #[test]
    fn open_server_log_refuses_to_replace_a_symlink_at_the_rotated_name() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("obsctl.log");
        let rotated = dir.path().join("obsctl.log.1");
        let elsewhere = dir.path().join("elsewhere.log");
        write_log_of_len(&path, b"active-log", MAX_LOG_FILE_BYTES + 1);
        std::fs::write(&elsewhere, b"do-not-touch").unwrap();
        symlink(&elsewhere, &rotated).unwrap();

        assert!(open_server_log(&path).is_err());
        assert_eq!(std::fs::read(&elsewhere).unwrap(), b"do-not-touch");
        assert!(
            std::fs::symlink_metadata(&rotated)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(file_prefix(&path, b"active-log".len()), b"active-log");
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            MAX_LOG_FILE_BYTES + 1
        );
    }

    #[test]
    fn open_server_log_refuses_to_replace_a_directory_at_the_rotated_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("obsctl.log");
        let rotated = dir.path().join("obsctl.log.1");
        write_log_of_len(&path, b"active-log", MAX_LOG_FILE_BYTES + 1);
        std::fs::create_dir(&rotated).unwrap();

        assert!(open_server_log(&path).is_err());
        assert!(rotated.is_dir());
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            MAX_LOG_FILE_BYTES + 1
        );
    }

    #[test]
    fn open_server_log_rotates_in_a_group_writable_directory() {
        let dir = crate::test_support::fs::private_tempdir();
        let parent = dir.path().join("shared");
        std::fs::create_dir(&parent).unwrap();
        crate::test_support::fs::set_permissions_for_test(&parent, 0o775);
        let path = parent.join("obsctl.log");
        write_log_of_len(&path, b"active-log", MAX_LOG_FILE_BYTES + 1);

        let file = open_server_log(&path).unwrap();
        drop(file);

        let rotated = parent.join("obsctl.log.1");
        assert_eq!(file_prefix(&rotated, b"active-log".len()), b"active-log");
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
    }

    #[test]
    fn open_server_log_does_not_rotate_in_a_world_writable_directory() {
        let dir = crate::test_support::fs::private_tempdir();
        let parent = dir.path().join("shared");
        std::fs::create_dir(&parent).unwrap();
        crate::test_support::fs::set_permissions_for_test(&parent, 0o777);
        let path = parent.join("obsctl.log");
        write_log_of_len(&path, b"active-log", MAX_LOG_FILE_BYTES + 1);

        assert!(open_server_log(&path).is_err());
        assert!(!parent.join("obsctl.log.1").exists());
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            MAX_LOG_FILE_BYTES + 1
        );
    }

    #[test]
    fn default_log_path_is_in_local_state() {
        if let Some(path) = default_log_path() {
            let s = path.to_string_lossy();
            assert!(s.contains("obsctl"), "path should contain obsctl: {s}");
            assert!(s.ends_with("obsctl.log"), "should end with obsctl.log: {s}");
        }
    }
}
