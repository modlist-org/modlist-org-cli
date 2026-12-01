//! The modlist.org look on a terminal: the Overlayer V5 palette, hairlines and text measuring.
//!
//! Mirrors `app/assets/css/tokens.css` in modlist-org. A terminal's background is not ours to
//! choose, so ink is the terminal's own foreground and the accent is the fill tone, which reads on
//! dark and light alike.

use std::sync::OnceLock;

use anstyle::{Ansi256Color, AnsiColor, Color, RgbColor, Style};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const MAX_WIDTH: usize = 100;

#[derive(Clone, Copy)]
pub enum Tone {
    /// `--color-accent-fill`
    Accent,
    /// `--color-muted`
    Muted,
    /// `--color-field-edge`
    Rule,
    /// `--color-success`
    Success,
    /// `--color-warning`
    Warning,
    /// `--color-danger`
    Danger,
}

impl Tone {
    /// The tone in truecolor, 256 colours and the 16 ANSI colours.
    fn shades(self) -> (RgbColor, u8, AnsiColor) {
        match self {
            Self::Accent => (RgbColor(0x6b, 0x78, 0xff), 69, AnsiColor::BrightBlue),
            Self::Muted => (RgbColor(0x8d, 0x8b, 0xa6), 103, AnsiColor::BrightBlack),
            Self::Rule => (RgbColor(0x73, 0x71, 0x8b), 60, AnsiColor::BrightBlack),
            Self::Success => (RgbColor(0x5e, 0xc3, 0x91), 72, AnsiColor::Green),
            Self::Warning => (RgbColor(0xf0, 0xb4, 0x5b), 215, AnsiColor::Yellow),
            Self::Danger => (RgbColor(0xe2, 0x67, 0x6d), 167, AnsiColor::Red),
        }
    }

    pub fn color(self) -> Color {
        static DEPTH: OnceLock<(bool, bool)> = OnceLock::new();
        let (truecolor, indexed) = *DEPTH.get_or_init(|| {
            let var = |name| std::env::var(name).unwrap_or_default();
            let truecolor =
                matches!(var("COLORTERM").as_str(), "truecolor" | "24bit") || std::env::var_os("WT_SESSION").is_some();
            (truecolor, var("TERM").contains("256color"))
        });
        let (rgb, index, ansi) = self.shades();
        if truecolor {
            rgb.into()
        } else if indexed {
            Ansi256Color(index).into()
        } else {
            ansi.into()
        }
    }
}

// Escapes are always written; anstream drops them where colour is off.
fn paint(style: Style, text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    format!("{style}{text}{style:#}")
}

pub fn tone(tone: Tone, text: &str) -> String {
    paint(Style::new().fg_color(Some(tone.color())), text)
}

pub fn bold(text: &str) -> String {
    paint(Style::new().bold(), text)
}

pub fn bold_tone(tone: Tone, text: &str) -> String {
    paint(Style::new().bold().fg_color(Some(tone.color())), text)
}

pub fn muted(text: &str) -> String {
    tone(Tone::Muted, text)
}

pub fn accent(text: &str) -> String {
    tone(Tone::Accent, text)
}

pub fn hairline() -> String {
    tone(Tone::Rule, &"─".repeat(width()))
}

/// Columns to lay out in; capped so rows stay readable on wide terminals.
pub fn width() -> usize {
    let columns = terminal_size::terminal_size().map_or(80, |(w, _)| usize::from(w.0));
    columns.clamp(40, MAX_WIDTH)
}

/// Text from the site is written by anyone. Drop control characters so it cannot drive the
/// terminal, and bidirectional overrides so it cannot reorder what is shown around it.
pub fn clean(text: &str) -> String {
    text.chars().filter(|&c| !is_unsafe(c) || c == '\n' || c == '\t').collect()
}

/// `clean`, on a single line.
pub fn clean_line(text: &str) -> String {
    let spaced: String =
        text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|&c| !is_unsafe(c)).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_unsafe(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

pub fn text_width(text: &str) -> usize {
    text.width()
}

/// Cut to `max` columns, ending in an ellipsis when something was dropped.
pub fn truncate(text: &str, max: usize) -> String {
    if text.width() <= max {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + 1 > max {
            break;
        }
        used += w;
        out.push(c);
    }
    out.push('…');
    out
}

/// 12345 -> 12,345
pub fn group_digits(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `left` and `right` at the two edges. Takes plain text to measure and painted text to show.
pub fn edges(left: (&str, &str), right: (&str, &str)) -> String {
    let gap = width().saturating_sub(left.0.width() + right.0.width()).max(1);
    format!("{}{}{}", left.1, " ".repeat(gap), right.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_drops_escapes_and_overrides() {
        assert_eq!(clean("a\u{1b}[31mb\u{9b}c\u{202e}d\ne"), "a[31mbcd\ne");
        assert_eq!(clean_line("a\r\n\tb\u{7}  c"), "a b c");
    }

    #[test]
    fn truncate_counts_columns() {
        assert_eq!(truncate("overlayer", 9), "overlayer");
        assert_eq!(truncate("overlayer", 5), "over…");
        assert_eq!(truncate("얼불춤모드", 6), "얼불…");
    }

    #[test]
    fn digits_are_grouped() {
        assert_eq!(group_digits(7), "7");
        assert_eq!(group_digits(1000), "1,000");
        assert_eq!(group_digits(1234567), "1,234,567");
    }
}
