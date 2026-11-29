//! A palette line in, a `Command` out.

use super::command::Command;
use super::error::{PaletteParseError, ParseResult};
use super::tokenizer::tokenize;
use super::vocabulary::{find_spec, normalize_command_name};
use crate::config::ui::PALETTE_PREFIXES;

pub fn parse(input: &str) -> ParseResult<Command> {
    let input = input.trim().trim_start_matches(PALETTE_PREFIXES);
    if input.is_empty() {
        return Err(PaletteParseError::Empty);
    }

    let tokens = tokenize(input)?;
    let (head, args) = tokens.split_first().ok_or(PaletteParseError::Empty)?;

    let name = normalize_command_name(&head.text)?;
    let spec =
        find_spec(&name).ok_or_else(|| PaletteParseError::UnknownCommand(head.text.clone()))?;

    if args.len() != spec.arity {
        return Err(PaletteParseError::WrongArity {
            command: spec.canonical,
            expected: spec.arity,
            got: args.len(),
        });
    }

    (spec.build)(args)
}
