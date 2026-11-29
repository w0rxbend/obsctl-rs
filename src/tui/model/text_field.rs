//! A single-line text input with a cursor.

/// A one-line text field.
///
/// Deliberately not shared with [`CommandPaletteState`]: that one is a command
/// *line*, and every one of its editing rules is written around the prompt
/// character it always keeps at the front — `clear_to_prefix` keeps the first
/// character, which here would leave the first letter of the name behind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextField {
    pub value: String,
}

impl TextField {
    pub fn push(&mut self, c: char) {
        self.value.push(c);
    }

    pub fn backspace(&mut self) {
        self.value.pop();
    }

    pub fn clear(&mut self) {
        self.value.clear();
    }

    /// Ctrl-W — drop the word before the cursor along with the spaces that
    /// trail it, so a second press does not have to eat the gap first.
    pub fn delete_word(&mut self) {
        let end = match self.value.trim_end().rfind(' ') {
            Some(space) => space + 1,
            None => 0,
        };
        self.value.truncate(end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deleting_a_word_from_a_text_field_takes_the_spaces_with_it() {
        let mut field = TextField {
            value: "late night  ".to_string(),
        };
        field.delete_word();
        assert_eq!(field.value, "late ");
        field.delete_word();
        assert_eq!(field.value, "");
        field.delete_word();
        assert_eq!(field.value, "");
    }

    #[test]
    fn text_field_backspace_drops_one_char_and_tolerates_empty() {
        let mut field = TextField {
            value: "кіт".to_string(),
        };
        field.backspace();
        assert_eq!(field.value, "кі");

        let mut empty = TextField::default();
        empty.backspace();
        assert_eq!(empty.value, "");
    }
}
