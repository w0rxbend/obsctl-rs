//! Reading a command's arguments: the target and the volume percentage.

use super::command::Command;
use super::error::{PaletteParseError, ParseResult};
use super::tokenizer::Token;
use crate::domain::names::checked_target;
use crate::domain::volume::VolumePercent;

/// The single target argument of a one-argument command. Safe to index
/// because [`parse`] has already checked the count.
pub(super) fn target_of(args: &[Token]) -> ParseResult<String> {
    Ok(checked_target(&args[0].text)?)
}

/// `vol <target> <percent>` is the only command with two arguments and the
/// only one that rejects a quoted argument, so it gets a named builder rather
/// than an inline one.
pub(super) fn build_set_volume(args: &[Token]) -> ParseResult<Command> {
    if args[1].quoted {
        return Err(PaletteParseError::QuotedVolume);
    }
    let percent = parse_volume_percent(&args[1].text)?;
    Ok(Command::SetVolume {
        target: checked_target(&args[0].text)?,
        percent,
    })
}

/// Parse `value` as a volume percentage, an integer between 0 and 100,
/// describing any failure in the words the user would recognise, e.g.
/// `volume must be an integer 0-100, got "loud"`.
///
/// Surrounding whitespace is a failure rather than something to trim: a
/// palette argument reaches here already tokenized, so a space inside it means
/// the user quoted something they did not mean to.
pub(super) fn parse_volume_percent(value: &str) -> ParseResult<u8> {
    if value.trim() != value {
        return Err(PaletteParseError::VolumeNotInteger(value.to_string()));
    }

    let parsed = value
        .parse::<u64>()
        .map_err(|_| PaletteParseError::VolumeNotInteger(value.to_string()))?;

    match VolumePercent::from_u64(parsed) {
        Some(percent) => Ok(percent.get()),
        None => Err(PaletteParseError::VolumeOutOfRange(parsed)),
    }
}
