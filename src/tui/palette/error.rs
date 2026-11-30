//! Why a palette line did not parse, as data; the words come from the locale.

use std::fmt;

use rust_i18n::t;

use crate::domain::errors::DomainError;
use crate::error::ObsctlError;

/// A palette line that is not a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteParseError {
    Empty,
    UnterminatedQuote,
    UnknownCommand(String),
    WrongArity {
        command: &'static str,
        expected: usize,
        got: usize,
    },
    QuotedVolume,
    /// The volume is not a plain integer; carries what was typed.
    VolumeNotInteger(String),
    VolumeOutOfRange(u64),
    /// A command or target name the shared name rules refused; carries the
    /// rule's own explanation.
    InvalidName(String),
}

pub type ParseResult<T> = Result<T, PaletteParseError>;

impl From<DomainError> for PaletteParseError {
    /// Name checks in the domain speak `DomainError`. Only a bad target is a
    /// parse failure; anything else is still shown as the name the user typed.
    fn from(error: DomainError) -> Self {
        match error {
            DomainError::CommandParse(detail) => Self::InvalidName(detail),
            other => Self::InvalidName(other.to_string()),
        }
    }
}

impl From<ObsctlError> for PaletteParseError {
    fn from(error: ObsctlError) -> Self {
        match error {
            ObsctlError::CommandParseError(detail) => Self::InvalidName(detail),
            other => Self::InvalidName(other.to_string()),
        }
    }
}

impl fmt::Display for PaletteParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let detail = match self {
            Self::Empty => t!("tui.palette_error.empty"),
            Self::UnterminatedQuote => t!("tui.palette_error.unterminated_quote"),
            Self::UnknownCommand(command) => {
                t!("tui.palette_error.unknown_command", command = command)
            }
            Self::WrongArity {
                command,
                expected: 1,
                got,
            } => t!(
                "tui.palette_error.wrong_arity_one",
                command = command,
                got = got
            ),
            Self::WrongArity {
                command,
                expected,
                got,
            } => t!(
                "tui.palette_error.wrong_arity",
                command = command,
                expected = expected,
                got = got
            ),
            Self::QuotedVolume => t!("tui.palette_error.quoted_volume"),
            Self::VolumeNotInteger(value) => t!(
                "tui.palette_error.volume_not_integer",
                value = format!("{value:?}")
            ),
            Self::VolumeOutOfRange(value) => {
                t!("tui.palette_error.volume_out_of_range", value = value)
            }
            Self::InvalidName(detail) => detail.clone().into(),
        };
        write!(
            f,
            "{}",
            t!("tui.palette_error.prefix", detail = detail.as_ref())
        )
    }
}
