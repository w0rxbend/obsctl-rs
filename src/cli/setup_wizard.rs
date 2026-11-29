//! First-run setup: ask for the OBS connection and write a minimal config.
//!
//! Input and output are parameters, so the wizard runs against in-memory
//! buffers in tests; the CLI passes stdin and stderr.

use std::io::{BufRead, Write};
use std::path::Path;

use rust_i18n::t;

use crate::config::model::Config;
use crate::config::schema;
use crate::config::secrets::resolve_connection_password;
use crate::config::writer;

/// Interactively prompt for OBS connection details and write a minimal config
/// file to `config_path`.
pub(crate) fn run(
    config_path: &Path,
    input: &mut impl BufRead,
    output: &mut impl Write,
) -> std::io::Result<()> {
    writeln!(
        output,
        "{}",
        t!("cli.setup.no_config_found", path = config_path.display())
    )?;
    write!(output, "{}", t!("cli.setup.create_minimal"))?;

    let mut prompt = Prompt { input, output };
    let host = prompt.line(&t!("cli.setup.prompt_host"), "127.0.0.1")?;
    let port = prompt.port()?;
    let password = loop {
        let value = prompt.line(&t!("cli.setup.prompt_password"), "")?;
        if let Err(error) = resolve_connection_password(Some(&value), "") {
            writeln!(prompt.output, "  {}", error.config_field_message())?;
            continue;
        }
        break value;
    };
    schema::validate_connection_host(&host).map_err(|e| std::io::Error::other(e.to_string()))?;

    let mut config = Config::default();
    config.connection.host = host;
    config.connection.port = port;
    config.connection.password_env = String::new();
    if !password.is_empty() {
        config.connection.password = Some(password);
    }

    writer::write_atomic(&config, config_path).map_err(|e| std::io::Error::other(e.to_string()))?;

    write!(
        prompt.output,
        "{}",
        t!("cli.setup.written", path = config_path.display())
    )?;
    Ok(())
}

/// One question at a time over the wizard's input and output.
struct Prompt<'a, R, W> {
    input: &'a mut R,
    output: &'a mut W,
}

impl<R: BufRead, W: Write> Prompt<'_, R, W> {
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

    /// Ask for one value; an empty answer (or end of input) takes `default`.
    fn line(&mut self, label: &str, default: &str) -> std::io::Result<String> {
        if default.is_empty() {
            write!(self.output, "  {label}: ")?;
        } else {
            write!(self.output, "  {label} [{default}]: ")?;
        }
        self.output.flush()?;

        let mut buf = String::new();
        self.input.read_line(&mut buf)?;
        let trimmed = buf.trim();
        Ok(if trimmed.is_empty() {
            default.to_string()
        } else {
            trimmed.to_string()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::loader;

    fn run_with(answers: &str) -> (tempfile::TempDir, std::path::PathBuf, String) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        let mut output = Vec::new();
        run(&path, &mut answers.as_bytes(), &mut output).unwrap();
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
        let (_dir, path, output) = run_with("obs.local\n0\nnope\n4456\nsecret\n");
        let config = loader::load_or_default(&path).unwrap();
        assert_eq!(config.connection.host, "obs.local");
        assert_eq!(config.connection.port, 4456);
        assert_eq!(config.connection.password.as_deref(), Some("secret"));
        assert!(output.contains(&*t!("cli.setup.port_out_of_range")));
        assert!(output.contains(&*t!("cli.setup.port_invalid")));
    }
}
