//! ANSI screens as styled text for the page: the help screens of `WCCMMHLP.MSG` are drawn
//! for an 80-column terminal with colours and cursor moves, so they're played into a small
//! virtual screen and read back as lines of styled runs.

use serde_json::{Value, json};

/// A character's look: foreground and background colour (0-7, the ANSI order: black, red,
/// green, yellow, blue, magenta, cyan, white) and bold (bright).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Style {
    fg: u8,
    bg: u8,
    bold: bool,
}

const PLAIN: Style = Style {
    fg: 7,
    bg: 0,
    bold: false,
};

/// A screen being drawn.
struct Screen {
    lines: Vec<Vec<(char, Style)>>,
    row: usize,
    col: usize,
    saved: (usize, usize),
    style: Style,
}

impl Screen {
    fn put(&mut self, c: char) {
        while self.lines.len() <= self.row {
            self.lines.push(Vec::new());
        }
        let line = &mut self.lines[self.row];
        while line.len() < self.col {
            line.push((' ', self.style));
        }
        if self.col < line.len() {
            line[self.col] = (c, self.style);
        } else {
            line.push((c, self.style));
        }
        self.col += 1;
    }

    fn sgr(&mut self, params: &[u32]) {
        if params.is_empty() {
            self.style = PLAIN;
        }
        for &p in params {
            match p {
                0 => self.style = PLAIN,
                1 => self.style.bold = true,
                22 => self.style.bold = false,
                7 => (self.style.fg, self.style.bg) = (self.style.bg, self.style.fg),
                30..=37 => self.style.fg = (p - 30) as u8,
                // the bright colours some terminals take (aixterm): the bold half of 30-37
                90..=97 => (self.style.fg, self.style.bold) = ((p - 90) as u8, true),
                39 => self.style.fg = PLAIN.fg,
                40..=47 => self.style.bg = (p - 40) as u8,
                100..=107 => self.style.bg = (p - 100) as u8,
                49 => self.style.bg = PLAIN.bg,
                _ => {} // blink and the rest: no look of their own here
            }
        }
    }
}

/// Plays `text` (lines broken by `\r` or `\n`) into a screen: its lines, each a list of
/// runs `{"t": text, "fg": 0-7, "bg": 0-7, "b": bold}`. Trailing blank runs are dropped.
pub fn render(text: &str) -> Value {
    let mut s = Screen {
        lines: Vec::new(),
        row: 0,
        col: 0,
        saved: (0, 0),
        style: PLAIN,
    };
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' | '\n' => {
                s.row += 1;
                s.col = 0;
            }
            '\x1b' if chars.peek() == Some(&'[') => {
                chars.next();
                let mut raw = String::new();
                let mut end = None;
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        end = Some(c);
                        break;
                    }
                    raw.push(c);
                }
                let params: Vec<u32> = raw
                    .split(';')
                    .filter(|p| !p.is_empty())
                    .filter_map(|p| p.parse().ok())
                    .collect();
                let n = params.first().copied().unwrap_or(1) as usize;
                match end {
                    Some('m') => s.sgr(&params),
                    Some('C') => s.col += n,
                    Some('D') => s.col = s.col.saturating_sub(n),
                    Some('A') => s.row = s.row.saturating_sub(n),
                    Some('B') => s.row += n,
                    Some('s') => s.saved = (s.row, s.col),
                    Some('u') => (s.row, s.col) = s.saved,
                    Some('J') if n == 2 => {
                        s.lines.clear();
                        (s.row, s.col) = (0, 0);
                    }
                    _ => {}
                }
            }
            '\x1b' => {}
            c if c.is_control() => {}
            c => s.put(c),
        }
    }
    // drop the blank lines at the end
    while s
        .lines
        .last()
        .is_some_and(|l| l.iter().all(|(c, _)| c.is_whitespace()))
    {
        s.lines.pop();
    }
    s.lines
        .iter()
        .map(|line| {
            let mut runs: Vec<(String, Style)> = Vec::new();
            for &(c, st) in line {
                match runs.last_mut() {
                    Some((t, last)) if *last == st => t.push(c),
                    _ => runs.push((c.to_string(), st)),
                }
            }
            runs.into_iter()
                .map(|(t, st)| json!({"t": t, "fg": st.fg, "bg": st.bg, "b": st.bold}))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_cursor_moves_and_lines() {
        let v = render("\x1b[2J\x1b[0;1;33mWAR\x1b[3C\x1b[0mx\rnext\x1b[s\x1b[5Cy\x1b[u!\r\r");
        assert_eq!(
            v,
            json!([
                [{"t": "WAR", "fg": 3, "bg": 0, "b": true},
                 {"t": "   x", "fg": 7, "bg": 0, "b": false}],
                [{"t": "next!    y", "fg": 7, "bg": 0, "b": false}],
            ])
        );
    }

    #[test]
    fn bright_colour_codes_are_the_bold_colours() {
        assert_eq!(
            render("\x1b[91mred\x1b[0m \x1b[104mblue"),
            json!([[{"t": "red", "fg": 1, "bg": 0, "b": true},
                    {"t": " ", "fg": 7, "bg": 0, "b": false},
                    {"t": "blue", "fg": 7, "bg": 4, "b": false}]])
        );
    }

    #[test]
    fn a_clear_starts_the_screen_again() {
        assert_eq!(
            render("old\r\x1b[2Jnew"),
            json!([[{"t": "new", "fg": 7, "bg": 0, "b": false}]])
        );
    }
}
