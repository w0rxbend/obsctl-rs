//! The command palette: its input line, history and completions.

use crate::domain::parser::DEFAULT_PALETTE_PREFIX;

#[derive(Debug, Clone)]
pub struct CommandPaletteState {
    pub active: bool,
    pub input: String,
    pub completions: Vec<String>,
    pub completion_idx: Option<usize>,
    /// Character the command line opens with — `ui.command_palette_prefix`.
    pub prefix: char,
}

impl Default for CommandPaletteState {
    fn default() -> Self {
        Self {
            active: false,
            input: String::new(),
            completions: Vec::new(),
            completion_idx: None,
            prefix: DEFAULT_PALETTE_PREFIX,
        }
    }
}

impl CommandPaletteState {
    /// Open the palette on a fresh line: the prompt `prefix` followed by
    /// `seed`, which the `<leader>f…` mappings use to jump straight into a
    /// half-typed command (`":scene "`).
    ///
    /// The counterpart to [`close`](CommandPaletteState::close), and here for
    /// the same reason: opening was four field assignments at the call site,
    /// so a field added later could be reset on the way out and forgotten on
    /// the way in.
    pub fn open(&mut self, prefix: char, seed: &str) {
        self.active = true;
        self.input.clear();
        self.input.push(prefix);
        self.input.push_str(seed);
        self.completion_idx = None;
    }

    /// Dismiss the palette, discarding whatever was typed and any completions
    /// offered for it.
    ///
    /// One method rather than four field assignments at each of the two call
    /// sites, so a field added later cannot be reset in one place and not the
    /// other — which would leave a stale completion list to reappear the next
    /// time the palette opens.
    pub fn close(&mut self) {
        self.active = false;
        self.input.clear();
        self.completions.clear();
        self.completion_idx = None;
    }

    /// Ctrl-U — wipe the line back to its prompt prefix.
    pub fn clear_to_prefix(&mut self) {
        self.input = self.input.chars().take(1).collect();
    }

    /// Ctrl-W — delete the word before the cursor, never eating the prefix.
    pub fn delete_word(&mut self) {
        let floor = self.input.chars().next().map(char::len_utf8).unwrap_or(0);
        let mut end = self.input.len();
        while end > floor && self.input[..end].ends_with(' ') {
            end -= 1;
        }
        while end > floor && !self.input[..end].ends_with(' ') {
            end -= 1;
            while end > floor && !self.input.is_char_boundary(end) {
                end -= 1;
            }
        }
        self.input.truncate(end);
    }

    pub fn cycle_next(&mut self) {
        if self.completions.is_empty() {
            return;
        }
        let next = match self.completion_idx {
            None => 0,
            Some(i) => (i + 1) % self.completions.len(),
        };
        self.completion_idx = Some(next);
        self.input = self.completions[next].clone();
    }

    pub fn cycle_prev(&mut self) {
        if self.completions.is_empty() {
            return;
        }
        let prev = match self.completion_idx {
            None => self.completions.len() - 1,
            Some(0) => self.completions.len() - 1,
            Some(i) => i - 1,
        };
        self.completion_idx = Some(prev);
        self.input = self.completions[prev].clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_line_editing_never_eats_the_prompt_prefix() {
        let mut palette = CommandPaletteState {
            input: ":scene Main Camera".to_string(),
            ..Default::default()
        };

        palette.delete_word();
        assert_eq!(palette.input, ":scene Main ");
        palette.delete_word();
        assert_eq!(palette.input, ":scene ");
        palette.delete_word();
        assert_eq!(palette.input, ":");
        palette.delete_word();
        assert_eq!(palette.input, ":", "the prefix survives an empty line");

        palette.input = ":vol Mic 70".to_string();
        palette.clear_to_prefix();
        assert_eq!(palette.input, ":");
    }

    #[test]
    fn palette_line_editing_handles_multibyte_input() {
        let mut palette = CommandPaletteState {
            input: ":scene Каме́ра".to_string(),
            ..Default::default()
        };
        palette.delete_word();
        assert_eq!(palette.input, ":scene ");
    }
}
