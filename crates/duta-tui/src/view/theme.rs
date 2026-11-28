//! Colours and styles in one place.

use duta_core::model::Method;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, BorderType, Padding};

/// Panel borders: solid lines in a muted grey, so that content stands out.
const BORDER: Color = Color::DarkGray;
/// The border of the focused panel.
const BORDER_FOCUSED: Color = Color::Cyan;

/// A bordered panel with one column of horizontal padding.
///
/// The focused panel gets a thick cyan border and a title on a cyan background,
/// so it stands out even where colours are hard to tell apart.
pub fn panel(focused: bool) -> Block<'static> {
    let block = Block::bordered().padding(Padding::horizontal(1));
    if focused {
        block
            .border_type(BorderType::Thick)
            .border_style(Style::new().fg(BORDER_FOCUSED))
            .title_style(
                Style::new()
                    .fg(Color::Black)
                    .bg(BORDER_FOCUSED)
                    .add_modifier(Modifier::BOLD),
            )
    } else {
        block
            .border_type(BorderType::Plain)
            .border_style(Style::new().fg(BORDER))
            .title_style(Style::new().fg(Color::Reset)) // titles keep the default colour
    }
}

pub fn dim() -> Style {
    Style::new().fg(Color::DarkGray)
}

pub fn key_hint() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

pub fn info() -> Style {
    Style::new()
}
pub fn ok() -> Style {
    Style::new().fg(Color::Green)
}
pub fn warn() -> Style {
    Style::new().fg(Color::Yellow)
}
pub fn error() -> Style {
    Style::new().fg(Color::Red)
}

/// The highlighted row in lists.
pub fn selected(focused: bool) -> Style {
    if focused {
        Style::new().add_modifier(Modifier::REVERSED)
    } else {
        Style::new()
            .add_modifier(Modifier::BOLD)
            .bg(Color::DarkGray)
    }
}

/// `{{variables}}` in URLs and values.
pub fn variable() -> Style {
    Style::new().fg(Color::Cyan)
}

/// Section headings in the main pane.
pub fn heading() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

pub fn method(m: Method) -> Style {
    let color = match m {
        Method::Get => Color::Green,
        Method::Post => Color::Yellow,
        Method::Put => Color::Blue,
        Method::Patch => Color::Magenta,
        Method::Delete => Color::Red,
        Method::Head | Method::Options => Color::Cyan,
    };
    Style::new().fg(color).add_modifier(Modifier::BOLD)
}

/// Response status codes: 2xx green, 3xx cyan, 4xx yellow, 5xx red.
pub fn status(code: u16) -> Style {
    let color = match code {
        200..=299 => Color::Green,
        300..=399 => Color::Cyan,
        400..=499 => Color::Yellow,
        _ => Color::Red,
    };
    Style::new().fg(color).add_modifier(Modifier::BOLD)
}

pub fn json_key() -> Style {
    Style::new().fg(Color::Cyan)
}
pub fn json_string() -> Style {
    Style::new().fg(Color::Green)
}
pub fn json_number() -> Style {
    Style::new().fg(Color::Magenta)
}
pub fn json_literal() -> Style {
    Style::new().fg(Color::Yellow)
}
pub fn json_punct() -> Style {
    Style::new()
}

/// Search matches in the response pane; the current one stands out.
pub fn search_match(current: bool) -> Style {
    if current {
        Style::new()
            .fg(Color::Black)
            .bg(Color::Yellow)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(Color::Black).bg(Color::Cyan)
    }
}
