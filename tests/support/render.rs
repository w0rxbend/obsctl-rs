//! Rendering a widget into a test terminal and reading the cells back.

use ratatui::Terminal;
use ratatui::backend::TestBackend;

pub fn term(width: u16, height: u16) -> Terminal<TestBackend> {
    Terminal::new(TestBackend::new(width, height)).expect("terminal")
}

pub fn buf_string(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer().clone();
    let width = buf.area().width as usize;
    let height = buf.area().height as usize;
    let mut out = String::new();
    for y in 0..height {
        for x in 0..width {
            let cell = buf.cell((x as u16, y as u16)).unwrap();
            out.push_str(cell.symbol());
        }
        out.push('\n');
    }
    out
}

/// The pane spells its state in a 3-row block font; assert on the top row of
/// that art so the test fails if the word or the font stops rendering.
pub fn block_top_row(word: &str) -> String {
    obsctl_rs::tui::spinner::block_word(word, '█')[0].clone()
}

/// Foreground colors on the row the cursor is on, left to right.
pub fn row_foregrounds(
    terminal: &Terminal<TestBackend>,
    y: u16,
) -> Vec<Option<ratatui::style::Color>> {
    let buf = terminal.backend().buffer().clone();
    (0..buf.area().width)
        .map(|x| buf.cell((x, y)).unwrap().style().fg)
        .collect()
}

/// Which buffer row `needle` was printed on.
pub fn row_containing(terminal: &Terminal<TestBackend>, needle: &str) -> u16 {
    let out = buf_string(terminal);
    let index = out
        .lines()
        .position(|line| line.contains(needle))
        .unwrap_or_else(|| panic!("{needle:?} is not on screen:\n{out}"));
    u16::try_from(index).expect("row fits a u16")
}

/// Draw one frame at `width` x `height` and read it back as text.
pub fn render_to_string(width: u16, height: u16, draw: impl FnOnce(&mut ratatui::Frame)) -> String {
    let mut terminal = term(width, height);
    terminal.draw(draw).unwrap();
    buf_string(&terminal)
}
