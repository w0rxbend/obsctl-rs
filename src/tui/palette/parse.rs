//! A palette line in, a `Command` out.

use super::command::Command;
use super::tokenizer::tokenize;
use super::vocabulary::{find_spec, normalize_command_name};
use crate::config::ui::PALETTE_PREFIXES;
use crate::error::{ObsctlError, Result};

pub fn parse(input: &str) -> Result<Command> {
    let input = input.trim().trim_start_matches(PALETTE_PREFIXES);
    if input.is_empty() {
        return Err(ObsctlError::CommandParseError("empty command".to_string()));
    }

    let tokens = tokenize(input)?;
    let (head, args) = tokens
        .split_first()
        .ok_or_else(|| ObsctlError::CommandParseError("empty command".to_string()))?;

    let name = normalize_command_name(&head.text)?;
    let spec = find_spec(&name)
        .ok_or_else(|| ObsctlError::CommandParseError(format!("unknown command: {}", head.text)))?;

    if args.len() != spec.arity {
        // "1 argument", but "0 arguments" and "2 arguments".
        let noun = if spec.arity == 1 {
            "argument"
        } else {
            "arguments"
        };
        return Err(ObsctlError::CommandParseError(format!(
            "{} expects {} {noun}, got {}",
            spec.canonical,
            spec.arity,
            args.len()
        )));
    }

    (spec.build)(args)
}
