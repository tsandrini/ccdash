//! A kept shell drawn again on an empty screen: what a browser is sent
//! when it attaches to a shell that was running without it.
//!
//! tmux gives the scrollback, the screen and where the cursor is; this
//! turns them into bytes the terminal draws: the scrollback first (lines
//! joined as they were typed, so the terminal wraps them to its own
//! width), then exactly a screen of rows, which pushes the scrollback out
//! of view into the terminal's own history, then the cursor and the modes
//! the program had set. A program on the alternate screen (an editor, a
//! pager) gets the screen it left drawn first and its own on top.

/// What `display-message -p` is asked about a pane, in the order
/// [`Facts::parse`] reads it.
pub const FORMAT: &str = "#{pane_width} #{pane_height} #{cursor_x} #{cursor_y} #{alternate_on} \
    #{cursor_flag} #{keypad_cursor_flag} #{keypad_flag} #{mouse_standard_flag} \
    #{mouse_button_flag} #{mouse_any_flag} #{mouse_sgr_flag} #{pane_current_command}";

/// Shells that turn bracketed paste on at their prompt; tmux does not say
/// whether it is on.
const PASTE_AWARE: &[&str] = &["bash", "zsh", "fish"];

const RESET: &[u8] = b"\x1b[0m";

/// A pane as it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub height: u16,
    pub cursor: (u16, u16),
    /// A program holds the alternate screen.
    pub alternate: bool,
    pub cursor_shown: bool,
    pub application_cursor: bool,
    pub application_keypad: bool,
    /// Mouse reporting: presses, drags, every move, and the SGR encoding.
    pub mouse: [bool; 4],
    /// The program in the foreground.
    pub command: String,
}

impl Facts {
    /// Reads tmux's answer to [`FORMAT`]; none when it is not one.
    pub fn parse(line: &[u8]) -> Option<Self> {
        let line = std::str::from_utf8(line).ok()?;
        let mut fields = line.splitn(13, ' ');
        let mut number = || fields.next()?.parse::<u16>().ok();
        let (_width, height) = (number()?, number()?);
        let cursor = (number()?, number()?);
        let mut flag = || Some(fields.next()? == "1");
        Some(Self {
            height,
            cursor,
            alternate: flag()?,
            cursor_shown: flag()?,
            application_cursor: flag()?,
            application_keypad: flag()?,
            mouse: [flag()?, flag()?, flag()?, flag()?],
            command: fields.next().unwrap_or_default().to_owned(),
        })
    }
}

/// Exactly `height` rows of `lines`, each ending its colours, joined by
/// line breaks with none after the last.
fn rows(out: &mut Vec<u8>, lines: &[Vec<u8>], height: u16) {
    for row in 0..usize::from(height) {
        if row > 0 {
            out.extend_from_slice(b"\r\n");
        }
        if let Some(line) = lines.get(row) {
            out.extend_from_slice(line);
        }
        out.extend_from_slice(RESET);
    }
}

/// The bytes that draw the pane.
///
/// `screen` is what shows now; `saved` the screen a program on the
/// alternate screen left behind, when one is.
pub fn build(
    history: &[Vec<u8>],
    screen: &[Vec<u8>],
    saved: Option<&[Vec<u8>]>,
    facts: &Facts,
) -> Vec<u8> {
    let mut out = Vec::new();
    for line in history {
        out.extend_from_slice(line);
        out.extend_from_slice(RESET);
        out.extend_from_slice(b"\r\n");
    }
    match saved {
        Some(saved) => {
            rows(&mut out, saved, facts.height);
            out.extend_from_slice(b"\x1b[?1049h\x1b[H\x1b[2J");
            rows(&mut out, screen, facts.height);
        }
        None => rows(&mut out, screen, facts.height),
    }
    let (x, y) = facts.cursor;
    out.extend_from_slice(format!("\x1b[{};{}H", y + 1, x + 1).as_bytes());
    if !facts.cursor_shown {
        out.extend_from_slice(b"\x1b[?25l");
    }
    if facts.application_cursor {
        out.extend_from_slice(b"\x1b[?1h");
    }
    if facts.application_keypad {
        out.extend_from_slice(b"\x1b=");
    }
    for (on, mode) in facts.mouse.iter().zip(["1000", "1002", "1003", "1006"]) {
        if *on {
            out.extend_from_slice(format!("\x1b[?{mode}h").as_bytes());
        }
    }
    if PASTE_AWARE.contains(&facts.command.as_str()) {
        out.extend_from_slice(b"\x1b[?2004h");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &[&str]) -> Vec<Vec<u8>> {
        text.iter().map(|l| l.as_bytes().to_vec()).collect()
    }

    #[test]
    fn facts_are_read_from_tmux_s_answer() {
        let facts = Facts::parse(b"100 30 7 2 0 1 0 0 0 0 0 0 fish").unwrap();
        assert_eq!(facts.height, 30);
        assert_eq!(facts.cursor, (7, 2));
        assert!(!facts.alternate && facts.cursor_shown);
        assert_eq!(facts.command, "fish");
        // a program whose name has a space
        assert_eq!(
            Facts::parse(b"80 24 0 0 1 0 1 1 1 0 0 1 my tool")
                .unwrap()
                .command,
            "my tool"
        );
        assert_eq!(Facts::parse(b"no pane"), None);
    }

    #[test]
    fn the_screen_is_exactly_its_rows_under_the_scrollback() {
        let facts = Facts::parse(b"80 3 2 1 0 1 0 0 0 0 0 0 sh").unwrap();
        let out = build(
            &lines(&["old 1", "old 2"]),
            &lines(&["$ ls", "$ "]),
            None,
            &facts,
        );
        let text = String::from_utf8(out).unwrap();
        assert_eq!(
            text,
            "old 1\x1b[0m\r\nold 2\x1b[0m\r\n$ ls\x1b[0m\r\n$ \x1b[0m\r\n\x1b[0m\x1b[2;3H"
        );
    }

    #[test]
    fn a_program_on_the_alternate_screen_is_drawn_over_the_one_it_left() {
        let facts = Facts::parse(b"80 2 0 0 1 0 1 0 1 0 0 1 vim").unwrap();
        let out = build(&[], &lines(&["~ file"]), Some(&lines(&["$ vim"])), &facts);
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.starts_with("$ vim\x1b[0m\r\n\x1b[0m\x1b[?1049h\x1b[H\x1b[2J~ file"),
            "{text:?}"
        );
        // hidden cursor, application cursor keys, mouse presses in SGR; no bracketed paste for vim
        assert!(
            text.ends_with("\x1b[1;1H\x1b[?25l\x1b[?1h\x1b[?1000h\x1b[?1006h"),
            "{text:?}"
        );
    }

    #[test]
    fn a_shell_at_its_prompt_gets_bracketed_paste_back() {
        let facts = Facts::parse(b"80 1 2 0 0 1 0 0 0 0 0 0 fish").unwrap();
        let text = String::from_utf8(build(&[], &lines(&["> "]), None, &facts)).unwrap();
        assert!(text.ends_with("\x1b[1;3H\x1b[?2004h"), "{text:?}");
    }
}
