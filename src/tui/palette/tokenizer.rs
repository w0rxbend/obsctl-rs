//! Splitting a command line into words, honouring quotes and escapes.

use crate::error::{ObsctlError, Result};

/// One argument as the tokenizer produced it.
///
/// `quoted` is kept because one rule depends on it: a volume percentage has to
/// be a bare number, so `vol mic "70"` is a mistake worth reporting rather
/// than a target named `70`. The tokenizer used to return plain strings and
/// that rule was then guessed at from the raw input line — by testing whether
/// the line ended in a quote — which both missed `vol mic "7"0` (quoted, but
/// not ending in a quote) and would have misfired on any future command whose
/// last argument was legitimately quoted.
pub(super) struct Token {
    pub(super) text: String,
    pub(super) quoted: bool,
}

/// Split a command line into arguments, honouring quotes and backslash
/// escapes inside them.
///
/// Both quote styles work — `"Cam 1"` and `'Cam 1'` name the same scene — and
/// one style is literal inside the other, so a scene called `Cam "A"` can be
/// written `'Cam "A"'`. An escape (`\"`) works inside either.
///
/// Each token records whether any quote character took part in producing it,
/// which is the one thing about the original spelling a later rule needs; see
/// [`Token`].
pub(super) fn tokenize(input: &str) -> Result<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut current_quoted = false;
    let mut chars = input.chars().peekable();
    // Which quote character is open, if any: the other style stays literal
    // while it is.
    let mut open_quote: Option<char> = None;

    while let Some(c) = chars.next() {
        match c {
            '"' | '\'' => match open_quote {
                Some(q) if q == c => {
                    open_quote = None;
                    current_quoted = true;
                }
                Some(_) => current.push(c),
                None => {
                    open_quote = Some(c);
                    current_quoted = true;
                }
            },
            '\\' if open_quote.is_some() => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            ' ' | '\t' if open_quote.is_none() => {
                if !current.is_empty() {
                    tokens.push(Token {
                        text: std::mem::take(&mut current),
                        quoted: std::mem::take(&mut current_quoted),
                    });
                }
            }
            _ => current.push(c),
        }
    }

    if open_quote.is_some() {
        return Err(ObsctlError::CommandParseError(
            "unterminated quote".to_string(),
        ));
    }

    if !current.is_empty() {
        tokens.push(Token {
            text: current,
            quoted: current_quoted,
        });
    }

    Ok(tokens)
}

/// A candidate is written back into the command line verbatim (Tab and the
/// arrow keys replace the input with it), so a name containing a space or a
/// quote has to arrive quoted: `:scene Cam 1` parses as two arguments and
/// fails, while `:scene "Cam 1"` names the scene. Inner quotes and
/// backslashes are escaped the way the parser's tokenizer reads them.
pub(super) fn quote_argument(name: &str) -> String {
    if name
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\'))
    {
        let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    } else {
        name.to_string()
    }
}
