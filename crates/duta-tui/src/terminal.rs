//! Terminal setup and teardown.
//!
//! [`init`] enables raw mode, the alternate screen, bracketed paste and (where the
//! terminal supports it) the kitty keyboard protocol, so that `Ctrl+Enter` can be
//! told apart from `Enter`. [`restore`] undoes all of it. A panic hook restores the
//! terminal before the panic message is printed.

use std::io::{self, stdout};
use std::sync::atomic::{AtomicBool, Ordering};

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::supports_keyboard_enhancement;

/// Whether keyboard enhancement flags were pushed and must be popped again.
static KEYBOARD_ENHANCED: AtomicBool = AtomicBool::new(false);

/// Puts the terminal into TUI mode and installs the panic hook.
pub fn init() -> io::Result<DefaultTerminal> {
    // Enables raw mode and the alternate screen, and installs a panic hook that
    // calls `ratatui::restore`.
    let terminal = ratatui::try_init()?;
    install_panic_hook();
    enable_extras()?;
    Ok(terminal)
}

fn enable_extras() -> io::Result<()> {
    execute!(stdout(), EnableBracketedPaste)?;
    if matches!(supports_keyboard_enhancement(), Ok(true)) {
        execute!(
            stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
        KEYBOARD_ENHANCED.store(true, Ordering::SeqCst);
    }
    Ok(())
}

/// Hands the terminal back to the shell, for an external editor. Undo with
/// [`resume`].
pub fn suspend() {
    restore();
}

/// Takes the terminal back after [`suspend`] and forces a full redraw.
///
/// `Terminal::clear` is avoided: it asks the terminal for the cursor position and
/// fails if no answer comes. A fresh fullscreen `Terminal` starts with empty
/// buffers, so the next draw repaints everything, and it queries nothing.
pub fn resume(terminal: &mut DefaultTerminal) -> io::Result<()> {
    use ratatui::crossterm::{cursor, terminal as ct};
    ct::enable_raw_mode()?;
    execute!(
        stdout(),
        ct::EnterAlternateScreen,
        ct::Clear(ct::ClearType::All),
        cursor::Hide
    )?;
    enable_extras()?;
    *terminal = ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(stdout()))?;
    Ok(())
}

/// Runs `$VISUAL`, then `$EDITOR`, then `vi` (`notepad` on Windows) on `path`
/// and waits for it. The command is split on whitespace, so `code -w` works.
pub async fn edit(path: &std::path::Path) -> Result<(), String> {
    let editor = ["VISUAL", "EDITOR"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|e| !e.trim().is_empty()))
        .unwrap_or_else(|| if cfg!(windows) { "notepad" } else { "vi" }.into());
    let mut parts = editor.split_whitespace();
    let program = parts.next().unwrap_or("vi").to_owned();
    let args: Vec<String> = parts.map(str::to_owned).collect();
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let status = std::process::Command::new(&program)
            .args(&args)
            .arg(&path)
            .status()
            .map_err(|e| format!("could not run {program:?}: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("{program} exited with {status}"))
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Returns the terminal to its normal state. It is safe to call more than once.
pub fn restore() {
    restore_extras();
    ratatui::restore();
}

/// Undoes the settings that `ratatui::restore` doesn't know about.
fn restore_extras() {
    if KEYBOARD_ENHANCED.swap(false, Ordering::SeqCst) {
        let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
    }
    let _ = execute!(stdout(), DisableBracketedPaste);
}

/// Chains in front of the hook installed by `ratatui::try_init`, which leaves the
/// alternate screen and then prints the panic.
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_extras();
        previous(info);
    }));
}
