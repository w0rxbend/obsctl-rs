//! First-run setup: ask for the OBS connection and write a minimal config.
//!
//! Input and output are parameters, so the wizard runs against in-memory
//! buffers in tests; the CLI passes stdin and stderr. The password is the
//! exception: on a terminal it is read with echo off, and that flag lives on
//! the terminal file descriptor, not on the [`BufRead`] the other answers use.

use std::io::{BufRead, Write};
use std::path::Path;

use rust_i18n::t;

use crate::config::model::Config;
use crate::config::schema;
use crate::config::secrets::{resolve_connection_password, validate_password_env_name};
use crate::config::writer;

/// Whether the password the user types is shown on screen.
///
/// [`PasswordEcho::Hidden`] is only valid when `input` reads `fd`. Echo is a
/// property of that terminal, not of the reader.
#[derive(Clone, Copy)]
pub(crate) enum PasswordEcho {
    Hidden { fd: i32 },
    Visible,
}

/// Echo policy for [`run`] when its reader is the process standard input.
pub(crate) fn password_echo_for_stdin() -> PasswordEcho {
    if stdin_is_terminal() {
        PasswordEcho::Hidden {
            fd: libc::STDIN_FILENO,
        }
    } else {
        PasswordEcho::Visible
    }
}

/// Interactively prompt for OBS connection details and write a minimal config
/// file to `config_path`.
///
/// The host is accepted only when it passes connection validation, and that
/// happens before the port or the password is asked. The password is stored
/// in an environment variable unless the user explicitly chooses plaintext.
pub(crate) fn run(
    config_path: &Path,
    input: &mut impl BufRead,
    output: &mut impl Write,
    echo: PasswordEcho,
) -> std::io::Result<()> {
    writeln!(
        output,
        "{}",
        t!("cli.setup.no_config_found", path = config_path.display())
    )?;
    write!(output, "{}", t!("cli.setup.create_minimal"))?;

    let mut prompt = Prompt {
        input,
        output,
        echo,
    };
    let host = prompt.host()?;
    let port = prompt.port()?;
    let secret = prompt.secret()?;
    write_setup(config_path, host, port, secret)?;
    write!(
        prompt.output,
        "{}",
        t!("cli.setup.written", path = config_path.display())
    )?;
    Ok(())
}

enum StoredSecret {
    Environment(String),
    Plaintext(String),
}

/// Answers to the storage prompt. The prompt text in both locale files names
/// the same two tokens.
const ENV_STORAGE: &str = "1";
const PLAINTEXT_STORAGE: &str = "2";

fn write_setup(
    config_path: &Path,
    host: String,
    port: u16,
    secret: StoredSecret,
) -> std::io::Result<()> {
    let mut config = Config::default();
    config.connection.host = host;
    config.connection.port = port;
    match secret {
        StoredSecret::Environment(name) => {
            config.connection.password = None;
            config.connection.password_env = name;
        }
        StoredSecret::Plaintext(password) => {
            // Plaintext is the explicit second choice, so the env var is
            // cleared. An empty password means no authentication at all.
            config.connection.password_env = String::new();
            if !password.is_empty() {
                config.connection.password = Some(password);
            }
        }
    }
    writer::write_atomic(&config, config_path)
        .map_err(|error| std::io::Error::other(error.to_string()))
}

/// One question at a time over the wizard's input and output.
struct Prompt<'a, R, W> {
    input: &'a mut R,
    output: &'a mut W,
    echo: PasswordEcho,
}

impl<R: BufRead, W: Write> Prompt<'_, R, W> {
    fn host(&mut self) -> std::io::Result<String> {
        loop {
            let host = self.line(&t!("cli.setup.prompt_host"), "127.0.0.1")?;
            match schema::validate_connection_host(&host) {
                Ok(()) => return Ok(host),
                Err(error) => writeln!(self.output, "  {error}")?,
            }
        }
    }

    fn port(&mut self) -> std::io::Result<u16> {
        loop {
            let port_str = self.line(&t!("cli.setup.prompt_port"), "4455")?;
            match port_str.parse::<u16>() {
                Ok(0) => writeln!(self.output, "{}", t!("cli.setup.port_out_of_range"))?,
                Ok(port) => return Ok(port),
                Err(_) => writeln!(self.output, "{}", t!("cli.setup.port_invalid"))?,
            }
        }
    }

    fn secret(&mut self) -> std::io::Result<StoredSecret> {
        loop {
            let answer = self.line(&t!("cli.setup.prompt_password_storage"), ENV_STORAGE)?;
            match answer.as_str() {
                ENV_STORAGE => return Ok(StoredSecret::Environment(self.password_env_name()?)),
                PLAINTEXT_STORAGE => return Ok(StoredSecret::Plaintext(self.password()?)),
                _ => writeln!(self.output, "{}", t!("cli.setup.storage_invalid"))?,
            }
        }
    }

    fn password_env_name(&mut self) -> std::io::Result<String> {
        let default_name = Config::default().connection.password_env;
        loop {
            let name = self.line(&t!("cli.setup.prompt_password_env"), &default_name)?;
            match validate_password_env_name(&name) {
                Ok(valid) => {
                    writeln!(
                        self.output,
                        "{}",
                        t!("cli.setup.password_env_hint", name = valid)
                    )?;
                    return Ok(valid);
                }
                Err(error) => writeln!(self.output, "  {}", error.config_field_message())?,
            }
        }
    }

    fn password(&mut self) -> std::io::Result<String> {
        if matches!(self.echo, PasswordEcho::Visible) {
            writeln!(self.output, "{}", t!("cli.setup.password_visible"))?;
        }
        loop {
            let value = self.password_line()?;
            if let Err(error) = resolve_connection_password(Some(&value), "") {
                writeln!(self.output, "  {}", error.config_field_message())?;
                continue;
            }
            return Ok(value);
        }
    }

    /// Ask for one value. An empty answer (or end of input) takes `default`.
    ///
    /// The answer is trimmed. Do not use this for a password: surrounding
    /// spaces are part of the secret.
    fn line(&mut self, label: &str, default: &str) -> std::io::Result<String> {
        self.write_prompt(label, default)?;
        let trimmed = self.read_line_raw()?.trim().to_string();
        Ok(if trimmed.is_empty() {
            default.to_string()
        } else {
            trimmed
        })
    }

    fn password_line(&mut self) -> std::io::Result<String> {
        self.write_prompt(&t!("cli.setup.prompt_password"), "")?;
        let echo = self.echo;
        match echo {
            PasswordEcho::Hidden { fd } => {
                let line = {
                    let _guard = EchoGuard::suppress(fd)?;
                    self.read_line_raw()?
                };
                // The user's Enter was not echoed, so the next prompt would
                // stay on the password line without this newline.
                writeln!(self.output)?;
                Ok(line)
            }
            PasswordEcho::Visible => self.read_line_raw(),
        }
    }

    fn write_prompt(&mut self, label: &str, default: &str) -> std::io::Result<()> {
        if default.is_empty() {
            write!(self.output, "  {label}: ")?;
        } else {
            write!(self.output, "  {label} [{default}]: ")?;
        }
        self.output.flush()
    }

    fn read_line_raw(&mut self) -> std::io::Result<String> {
        let mut buf = String::new();
        self.input.read_line(&mut buf)?;
        Ok(without_line_ending(buf))
    }
}

/// Drop the line terminator only. Spaces and other characters stay.
fn without_line_ending(mut line: String) -> String {
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    line
}

fn stdin_is_terminal() -> bool {
    // SAFETY: `isatty` only queries the file type of fd 0. It does not change
    // process state and returns 0 when the fd is not a terminal.
    unsafe { libc::isatty(libc::STDIN_FILENO) == 1 }
}

/// Restores the previous terminal attributes, including echo, on drop.
struct EchoGuard {
    fd: i32,
    previous: libc::termios,
}

impl EchoGuard {
    fn suppress(fd: i32) -> std::io::Result<Self> {
        let previous = read_termios(fd)?;
        let mut hidden = previous;
        hidden.c_lflag &= !libc::ECHO;
        write_termios(fd, &hidden)?;
        Ok(Self { fd, previous })
    }
}

impl Drop for EchoGuard {
    fn drop(&mut self) {
        // Drop cannot report a failure. Trying the restore is still required:
        // a panic while the password is being read must not leave the
        // terminal with echo disabled.
        let _ = write_termios(self.fd, &self.previous);
    }
}

fn read_termios(fd: i32) -> std::io::Result<libc::termios> {
    let mut termios = std::mem::MaybeUninit::<libc::termios>::uninit();
    // SAFETY: `fd` is a descriptor the caller holds. `tcgetattr` writes one
    // `termios` through this pointer and does not retain it. A non-zero
    // return means the memory was not initialized.
    let rc = unsafe { libc::tcgetattr(fd, termios.as_mut_ptr()) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `tcgetattr` returned 0, so `termios` is initialized.
    Ok(unsafe { termios.assume_init() })
}

fn write_termios(fd: i32, termios: &libc::termios) -> std::io::Result<()> {
    // SAFETY: `termios` points at a live struct for this call. `tcsetattr`
    // only reads it. `TCSANOW` applies the change before the password is typed.
    let rc = unsafe { libc::tcsetattr(fd, libc::TCSANOW, termios) };
    if rc != 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::loader;
    use std::io::Write;
    use std::os::fd::{AsRawFd, FromRawFd};

    fn run_with(answers: &str) -> (tempfile::TempDir, std::path::PathBuf, String) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        let mut output = Vec::new();
        run(
            &path,
            &mut answers.as_bytes(),
            &mut output,
            PasswordEcho::Visible,
        )
        .unwrap();
        (dir, path, String::from_utf8(output).unwrap())
    }

    #[test]
    fn empty_answers_write_the_defaults() {
        let (_dir, path, output) = run_with("\n\n\n");
        let config = loader::load_or_default(&path).unwrap();
        assert_eq!(config.connection.host, "127.0.0.1");
        assert_eq!(config.connection.port, 4455);
        assert_eq!(config.connection.password, None);
        assert!(output.contains("[127.0.0.1]"), "{output}");
    }

    #[test]
    fn a_bad_port_is_asked_again() {
        let (_dir, path, output) = run_with("obs.local\n0\nnope\n4456\n2\nsecret\n");
        let config = loader::load_or_default(&path).unwrap();
        assert_eq!(config.connection.host, "obs.local");
        assert_eq!(config.connection.port, 4456);
        assert_eq!(config.connection.password.as_deref(), Some("secret"));
        assert_eq!(config.connection.password_env, "");
        assert!(output.contains(&*t!("cli.setup.port_out_of_range")));
        assert!(output.contains(&*t!("cli.setup.port_invalid")));
    }

    #[test]
    fn an_invalid_host_is_rejected_before_the_port_is_asked() {
        let (_dir, path, output) = run_with("bad host\n127.0.0.1\n\n\n");
        let host_error = output
            .find("connection.host must not contain control or whitespace")
            .unwrap_or_else(|| panic!("{output}"));
        let port_prompt = output
            .find(&*t!("cli.setup.prompt_port"))
            .unwrap_or_else(|| panic!("{output}"));
        assert!(host_error < port_prompt, "{output}");
        let config = loader::load_or_default(&path).unwrap();
        assert_eq!(config.connection.host, "127.0.0.1");
        assert_eq!(config.connection.port, 4455);
        assert_eq!(config.connection.password, None);
    }

    #[test]
    fn the_default_choice_stores_an_environment_variable_not_a_password() {
        let (_dir, path, output) = run_with("\n\n\n");
        let config = loader::load_or_default(&path).unwrap();
        assert_eq!(config.connection.password, None);
        assert_eq!(
            config.connection.password_env, "OBS_WEBSOCKET_PASSWORD",
            "{output}"
        );
        assert!(
            output.contains(&*t!(
                "cli.setup.password_env_hint",
                name = "OBS_WEBSOCKET_PASSWORD"
            )),
            "{output}"
        );
        assert!(
            !output.contains(&*t!("cli.setup.password_visible")),
            "{output}"
        );
    }

    #[test]
    fn an_invalid_environment_variable_name_is_asked_again() {
        let (_dir, path, output) = run_with("\n\n1\n1bad\nOBS_OK\n");
        let config = loader::load_or_default(&path).unwrap();
        assert_eq!(config.connection.password, None, "{output}");
        assert_eq!(config.connection.password_env, "OBS_OK", "{output}");
        assert!(
            output.contains("connection.password_env must be a valid environment variable name"),
            "{output}"
        );
    }

    #[test]
    fn a_bad_storage_choice_is_asked_again() {
        let (_dir, path, output) = run_with("\n\nnope\n2\n\n");
        let config = loader::load_or_default(&path).unwrap();
        assert_eq!(config.connection.password, None);
        assert_eq!(config.connection.password_env, "");
        assert!(
            output.contains(&*t!("cli.setup.storage_invalid")),
            "{output}"
        );
    }

    #[test]
    fn a_plaintext_password_keeps_surrounding_spaces() {
        let (_dir, path, output) = run_with("\n\n2\n  secret  \n");
        let config = loader::load_or_default(&path).unwrap();
        assert_eq!(
            config.connection.password.as_deref(),
            Some("  secret  "),
            "{output}"
        );
        assert_eq!(config.connection.password_env, "");
        assert!(!output.contains("secret"), "{output}");
        assert!(
            output.contains(&*t!("cli.setup.password_visible")),
            "{output}"
        );
    }

    #[test]
    fn a_whitespace_only_password_is_stored_as_typed() {
        let (_dir, path, _) = run_with("\n\n2\n   \n");
        let config = loader::load_or_default(&path).unwrap();
        assert_eq!(config.connection.password.as_deref(), Some("   "));
        assert_eq!(config.connection.password_env, "");
    }

    #[test]
    fn a_blank_plaintext_password_stores_no_secret() {
        let (_dir, path, _) = run_with("\n\n2\n\n");
        let config = loader::load_or_default(&path).unwrap();
        assert_eq!(config.connection.password, None);
        assert_eq!(config.connection.password_env, "");
    }

    #[test]
    fn a_password_with_a_control_character_is_asked_again() {
        let (_dir, path, output) = run_with("\n\n2\nsec\u{0001}ret\nkept\n");
        let config = loader::load_or_default(&path).unwrap();
        assert_eq!(
            config.connection.password.as_deref(),
            Some("kept"),
            "{output}"
        );
        assert!(
            output.contains("connection.password must not contain control characters"),
            "{output}"
        );
    }

    fn echo_enabled(fd: i32) -> bool {
        let termios = super::read_termios(fd).unwrap();
        (termios.c_lflag & libc::ECHO) != 0
    }

    fn pty_pair() -> (std::fs::File, std::fs::File) {
        let mut leader = -1;
        let mut follower = -1;
        // SAFETY: `openpty` writes the two new descriptors and does not retain
        // the pointers. Null name, termios, and winsize select the defaults.
        let rc = unsafe {
            libc::openpty(
                &mut leader,
                &mut follower,
                std::ptr::null_mut(),
                std::ptr::null::<libc::termios>(),
                std::ptr::null::<libc::winsize>(),
            )
        };
        assert_eq!(rc, 0, "openpty: {}", std::io::Error::last_os_error());
        // SAFETY: both descriptors came from `openpty` and are not owned
        // anywhere else. Each `File` closes its descriptor once.
        unsafe {
            (
                std::fs::File::from_raw_fd(leader),
                std::fs::File::from_raw_fd(follower),
            )
        }
    }

    #[test]
    fn suppressing_echo_clears_the_flag_and_restores_it() {
        let (_leader, follower) = pty_pair();
        let fd = follower.as_raw_fd();
        assert!(echo_enabled(fd), "a new pty starts with echo on");
        {
            let _guard = EchoGuard::suppress(fd).unwrap();
            assert!(!echo_enabled(fd), "the password must not be echoed");
        }
        assert!(echo_enabled(fd), "echo must be restored after the prompt");
    }

    /// Counts lines and records whether echo was off for the password line.
    struct EchoWatch {
        inner: std::io::BufReader<std::fs::File>,
        fd: i32,
        lines: usize,
        password_was_hidden: bool,
    }

    impl std::io::Read for EchoWatch {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.inner.read(buf)
        }
    }

    impl BufRead for EchoWatch {
        fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
            self.inner.fill_buf()
        }

        fn consume(&mut self, amt: usize) {
            self.inner.consume(amt);
        }

        fn read_line(&mut self, buf: &mut String) -> std::io::Result<usize> {
            self.lines += 1;
            // Host, port, storage choice, then the password.
            if self.lines == 4 {
                self.password_was_hidden = !echo_enabled(self.fd);
            }
            self.inner.read_line(buf)
        }
    }

    #[test]
    fn a_terminal_hides_the_password_while_it_is_read_and_does_not_trim_it() {
        let (mut leader, follower) = pty_pair();
        let fd = follower.as_raw_fd();
        leader.write_all(b"\n\n2\n  secret  \n").unwrap();
        let mut input = EchoWatch {
            inner: std::io::BufReader::new(follower),
            fd,
            lines: 0,
            password_was_hidden: false,
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        let mut output = Vec::new();
        run(&path, &mut input, &mut output, PasswordEcho::Hidden { fd }).unwrap();
        assert!(input.password_was_hidden);
        assert!(echo_enabled(fd), "echo must be back on after setup");
        let output = String::from_utf8(output).unwrap();
        assert!(!output.contains("secret"), "{output}");
        assert!(
            !output.contains(&*t!("cli.setup.password_visible")),
            "{output}"
        );
        let config = loader::load_or_default(&path).unwrap();
        assert_eq!(config.connection.password.as_deref(), Some("  secret  "));
        assert_eq!(config.connection.password_env, "");
    }
}
