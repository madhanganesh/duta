//! The keymap: the single source of truth for key bindings.
//!
//! [`map`] turns a key event into an [`Action`]. [`hints`] (for the status bar) and
//! [`help_sections`] (for the Help modal) are generated from the same table, so they
//! can't drift apart.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::action::Action;
use crate::state::{AppState, Focus, MainTab, Modal, PickerKind};

/// Where a binding applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ctx {
    /// Everywhere, including inside modals.
    Global,
    /// Anywhere outside modals and text fields.
    Nav,
    /// The request list has focus.
    Sidebar,
    /// The main pane has focus.
    Main,
    /// The workspace has no projects yet.
    Empty,
    Picker,
    Input,
    /// The URL field has the keyboard.
    UrlEdit,
    /// Typing a search in the response pane.
    Search,
    /// Typing a filter for the request list.
    ListFilter,
    /// The Request tab has focus.
    RequestTab,
    /// Editing a Request tab row.
    RowEdit,
    /// The body editor.
    BodyEdit,
    /// The response body is shown full-screen.
    Zoom,
    /// The request form (new or edit).
    Form,
    /// The unsaved-changes prompt when quitting.
    ConfirmQuit,
    /// The new-project form.
    ProjectForm,
    /// The delete-request prompt.
    ConfirmDelete,
    /// The Variables panel.
    Vars,
    /// Typing a variable's name or value.
    VarEdit,
    Help,
}

impl Ctx {
    pub fn title(self) -> &'static str {
        match self {
            Ctx::Global => "Everywhere",
            Ctx::Nav => "Navigation",
            Ctx::Sidebar => "Request list",
            Ctx::Main => "Main pane",
            Ctx::Empty => "Empty workspace",
            Ctx::Picker => "Pickers (project, env, method)",
            Ctx::UrlEdit => "Editing the URL",
            Ctx::Search => "Search prompt",
            Ctx::ListFilter => "Request list filter",
            Ctx::RequestTab => "Request tab",
            Ctx::RowEdit => "Editing a row",
            Ctx::BodyEdit => "Body editor",
            Ctx::Zoom => "Full-screen response",
            Ctx::Input => "Name prompt",
            Ctx::Form => "Request form",
            Ctx::ConfirmQuit => "Quit with unsaved changes",
            Ctx::ProjectForm => "New project form",
            Ctx::ConfirmDelete => "Delete a request",
            Ctx::Vars => "Variables panel",
            Ctx::VarEdit => "Editing a variable",
            Ctx::Help => "Help",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub code: KeyCode,
    pub mods: KeyModifiers,
}

const fn ch(c: char) -> Key {
    Key {
        code: KeyCode::Char(c),
        mods: KeyModifiers::NONE,
    }
}
const fn ctrl(c: char) -> Key {
    Key {
        code: KeyCode::Char(c),
        mods: KeyModifiers::CONTROL,
    }
}
const fn ctrl_key(code: KeyCode) -> Key {
    Key {
        code,
        mods: KeyModifiers::CONTROL,
    }
}
const fn key(code: KeyCode) -> Key {
    Key {
        code,
        mods: KeyModifiers::NONE,
    }
}

impl Key {
    /// Long form for the Help modal: `Ctrl+P`, `↑`, `Enter`.
    pub fn label(&self) -> String {
        let base = match self.code {
            KeyCode::Char(' ') => "Space".to_string(),
            KeyCode::Char(c) if self.mods.contains(KeyModifiers::CONTROL) => {
                c.to_ascii_uppercase().to_string()
            }
            KeyCode::Char(c) => c.to_string(),
            KeyCode::Up => "↑".into(),
            KeyCode::Down => "↓".into(),
            KeyCode::Left => "←".into(),
            KeyCode::Right => "→".into(),
            KeyCode::PageUp => "PgUp".into(),
            KeyCode::PageDown => "PgDn".into(),
            KeyCode::BackTab => "Shift+Tab".into(),
            KeyCode::Backspace => "Backspace".into(),
            // Named explicitly: crossterm prints Enter as "Return" on macOS.
            KeyCode::Enter => "Enter".into(),
            KeyCode::Esc => "Esc".into(),
            KeyCode::Tab => "Tab".into(),
            KeyCode::Home => "Home".into(),
            KeyCode::Delete => "Del".into(),
            KeyCode::End => "End".into(),
            other => other.to_string(),
        };
        if self.mods.contains(KeyModifiers::CONTROL) {
            format!("Ctrl+{base}")
        } else {
            base
        }
    }

    /// Short form for the status bar: `^P`.
    pub fn short_label(&self) -> String {
        match self.code {
            KeyCode::Char(c) if self.mods.contains(KeyModifiers::CONTROL) => {
                format!("^{}", c.to_ascii_uppercase())
            }
            _ => self.label(),
        }
    }

    fn matches(&self, ev: &KeyEvent) -> bool {
        // Shift is already part of the character ('G', '?') or the code (BackTab).
        let mut mods = ev.modifiers;
        if matches!(ev.code, KeyCode::Char(_) | KeyCode::BackTab) {
            mods.remove(KeyModifiers::SHIFT);
        }
        self.code == ev.code && self.mods == mods
    }
}

pub struct Binding {
    pub ctx: Ctx,
    pub keys: &'static [Key],
    pub action: Action,
    pub help: &'static str,
    /// Short status-bar hint, if this binding should be advertised there.
    pub hint: Option<&'static str>,
}

const fn bind(
    ctx: Ctx,
    keys: &'static [Key],
    action: Action,
    help: &'static str,
    hint: Option<&'static str>,
) -> Binding {
    Binding {
        ctx,
        keys,
        action,
        help,
        hint,
    }
}

use Action as A;
use Ctx::*;

pub static BINDINGS: &[Binding] = &[
    bind(Global, &[ctrl('c')], A::Quit, "Quit", None),
    bind(
        Global,
        // Ctrl+Enter is only distinguishable where the kitty protocol is supported.
        &[ctrl('r'), ctrl_key(KeyCode::Enter)],
        A::Send,
        "Run, also while typing in a field (where f types an f)",
        None,
    ),
    bind(
        Global,
        &[ctrl('s')],
        A::Save,
        "Save, also inside text fields (where s types an s)",
        Some("save"),
    ),
    bind(
        Global,
        &[ctrl('p')],
        A::OpenPicker(PickerKind::Project),
        "Projects, also inside text fields and popups",
        Some("project"),
    ),
    bind(
        Global,
        &[ctrl('e')],
        A::OpenPicker(PickerKind::Env),
        "Environments, also inside text fields and popups",
        Some("env"),
    ),
    bind(
        Nav,
        &[key(KeyCode::Tab)],
        A::FocusNext,
        "Focus the next pane",
        Some("focus"),
    ),
    bind(
        Nav,
        &[key(KeyCode::BackTab)],
        A::FocusPrev,
        "Focus the previous pane",
        None,
    ),
    bind(
        Nav,
        &[ch('s')],
        A::Save,
        "Save the selected request",
        Some("save"),
    ),
    bind(
        Nav,
        &[ch('p')],
        A::OpenPicker(PickerKind::Project),
        "Switch or create a project",
        Some("project"),
    ),
    bind(
        Nav,
        &[ch('n')],
        A::OpenPicker(PickerKind::Env),
        "Switch or create an environment (n is next match while searching)",
        Some("env"),
    ),
    bind(
        Nav,
        &[ch('f')],
        A::Send,
        "Fetch: run the request and show the response",
        Some("fetch"),
    ),
    bind(
        Nav,
        &[ch('r')],
        A::ToggleView,
        "Switch between the request and the response",
        Some("req/res"),
    ),
    bind(
        Nav,
        &[ch('x')],
        A::CancelRun,
        "Cancel the running request",
        None,
    ),
    bind(
        Nav,
        &[ch('H')],
        A::ToggleHeaders,
        "Show / hide response headers",
        None,
    ),
    bind(
        Nav,
        &[ch('i')],
        A::EditUrl,
        "Edit the URL and query in place (cursor at the end)",
        None,
    ),
    bind(Nav, &[ch('u')], A::Revert, "Revert unsaved changes", None),
    bind(
        Nav,
        &[ch('y')],
        A::Copy,
        "Copy the response body",
        Some("copy"),
    ),
    bind(
        Nav,
        &[ch('z')],
        A::ToggleZoom,
        "Response full-screen (for mouse selection)",
        Some("zoom"),
    ),
    bind(
        Nav,
        &[ch('v')],
        A::OpenVariables,
        "Variables for the current env",
        Some("vars"),
    ),
    bind(Nav, &[ctrl('n')], A::NewProject, "Create a project", None),
    bind(Nav, &[ch('?')], A::Help, "Show this help", Some("help")),
    bind(Nav, &[ch('q')], A::Quit, "Quit", Some("quit")),
    bind(
        Empty,
        &[ch('n')],
        A::NewProject,
        "Create a project",
        Some("new project"),
    ),
    bind(
        Sidebar,
        &[ch('j'), key(KeyCode::Down)],
        A::Down,
        "Next request",
        None,
    ),
    bind(
        Sidebar,
        &[ch('k'), key(KeyCode::Up)],
        A::Up,
        "Previous request",
        None,
    ),
    bind(
        Sidebar,
        &[ch('g'), key(KeyCode::Home)],
        A::Top,
        "First request",
        None,
    ),
    bind(
        Sidebar,
        &[ch('G'), key(KeyCode::End)],
        A::Bottom,
        "Last request",
        None,
    ),
    bind(
        Sidebar,
        &[ch('a')],
        A::AddRequest,
        "Add a request",
        Some("add"),
    ),
    bind(
        Sidebar,
        &[ch('e')],
        A::EditRequest,
        "Edit name, method and URL",
        Some("edit"),
    ),
    bind(
        Sidebar,
        &[ch('c')],
        A::DuplicateRequest,
        "Duplicate the request",
        None,
    ),
    bind(
        Sidebar,
        &[ch('d'), key(KeyCode::Delete)],
        A::DeleteRequest,
        "Delete the request (asks first)",
        None,
    ),
    bind(
        Sidebar,
        &[ch('E')],
        A::OpenEditor,
        "Open the request file in $EDITOR",
        None,
    ),
    bind(
        Sidebar,
        &[ch('/')],
        A::StartFilter,
        "Search the requests (name, method, URL)",
        None,
    ),
    bind(
        Sidebar,
        &[key(KeyCode::Esc)],
        A::Back,
        "Clear the search",
        None,
    ),
    bind(
        Sidebar,
        &[key(KeyCode::Enter)],
        A::Select,
        "Focus the main pane",
        None,
    ),
    bind(
        Main,
        &[ch('j'), key(KeyCode::Down)],
        A::Down,
        "Scroll down",
        None,
    ),
    bind(Main, &[ch('k'), key(KeyCode::Up)], A::Up, "Scroll up", None),
    bind(
        Main,
        &[key(KeyCode::PageDown)],
        A::PageDown,
        "Scroll down a page",
        None,
    ),
    bind(
        Main,
        &[key(KeyCode::PageUp)],
        A::PageUp,
        "Scroll up a page",
        None,
    ),
    bind(
        Main,
        &[ch('g'), key(KeyCode::Home)],
        A::Top,
        "Scroll to the top",
        None,
    ),
    bind(
        Main,
        &[ch('G'), key(KeyCode::End)],
        A::Bottom,
        "Scroll to the bottom",
        None,
    ),
    bind(
        Main,
        &[key(KeyCode::Esc)],
        A::Back,
        "Clear the search, or back to the request list",
        None,
    ),
    bind(
        Main,
        &[ch('/')],
        A::StartSearch,
        "Search the response",
        Some("search"),
    ),
    bind(
        Main,
        &[ch('n')],
        A::SearchNext,
        "Next match (without a search: environments)",
        None,
    ),
    bind(Main, &[ch('N')], A::SearchPrev, "Previous match", None),
    bind(
        Main,
        &[ch('t')],
        A::ToggleTable,
        "Table view of a JSON response",
        Some("table"),
    ),
    bind(
        Main,
        &[key(KeyCode::Left)],
        A::ScrollLeft,
        "Scroll the table left",
        None,
    ),
    bind(
        Main,
        &[key(KeyCode::Right)],
        A::ScrollRight,
        "Scroll the table right",
        None,
    ),
    bind(
        Picker,
        &[key(KeyCode::Down), ctrl('j')],
        A::Down,
        "Next item",
        None,
    ),
    bind(
        Picker,
        &[key(KeyCode::Up), ctrl('k')],
        A::Up,
        "Previous item",
        None,
    ),
    bind(
        Picker,
        &[key(KeyCode::Enter)],
        A::Confirm,
        "Open the item (or create it)",
        Some("open"),
    ),
    bind(
        Picker,
        &[ctrl('n')],
        A::Create,
        "Create a new one",
        Some("new"),
    ),
    bind(
        Picker,
        &[key(KeyCode::Backspace)],
        A::DeleteChar,
        "Delete a filter character",
        None,
    ),
    bind(
        Picker,
        &[key(KeyCode::Esc)],
        A::Cancel,
        "Close",
        Some("close"),
    ),
    bind(
        Input,
        &[key(KeyCode::Enter)],
        A::Confirm,
        "Create",
        Some("create"),
    ),
    bind(
        Input,
        &[key(KeyCode::Backspace)],
        A::DeleteChar,
        "Delete a character",
        None,
    ),
    bind(
        Input,
        &[key(KeyCode::Esc)],
        A::Cancel,
        "Cancel",
        Some("cancel"),
    ),
    bind(
        Zoom,
        &[ch('j'), key(KeyCode::Down)],
        A::Down,
        "Scroll down",
        None,
    ),
    bind(Zoom, &[ch('k'), key(KeyCode::Up)], A::Up, "Scroll up", None),
    bind(
        Zoom,
        &[key(KeyCode::PageDown), ch(' ')],
        A::PageDown,
        "Scroll down a page",
        None,
    ),
    bind(
        Zoom,
        &[key(KeyCode::PageUp)],
        A::PageUp,
        "Scroll up a page",
        None,
    ),
    bind(
        Zoom,
        &[ch('g'), key(KeyCode::Home)],
        A::Top,
        "Scroll to the top",
        None,
    ),
    bind(
        Zoom,
        &[ch('G'), key(KeyCode::End)],
        A::Bottom,
        "Scroll to the bottom",
        None,
    ),
    bind(Zoom, &[ch('y')], A::Copy, "Copy the body", Some("copy")),
    bind(Zoom, &[ch('f')], A::Send, "Fetch again", Some("fetch")),
    bind(Zoom, &[ch('/')], A::StartSearch, "Search", Some("search")),
    bind(Zoom, &[ch('n')], A::SearchNext, "Next match", None),
    bind(Zoom, &[ch('N')], A::SearchPrev, "Previous match", None),
    bind(
        Zoom,
        &[ch('t')],
        A::ToggleTable,
        "Table view",
        Some("table"),
    ),
    bind(
        Zoom,
        &[key(KeyCode::Left)],
        A::ScrollLeft,
        "Scroll the table left",
        None,
    ),
    bind(
        Zoom,
        &[key(KeyCode::Right)],
        A::ScrollRight,
        "Scroll the table right",
        None,
    ),
    bind(
        Zoom,
        &[ch('z'), key(KeyCode::Esc), ch('q')],
        A::ToggleZoom,
        "Back to the normal layout",
        Some("back"),
    ),
    bind(
        RequestTab,
        &[ch('j'), key(KeyCode::Down)],
        A::Down,
        "Next row",
        None,
    ),
    bind(
        RequestTab,
        &[ch('k'), key(KeyCode::Up)],
        A::Up,
        "Previous row",
        None,
    ),
    bind(
        RequestTab,
        &[ch('g'), key(KeyCode::Home)],
        A::Top,
        "First row",
        None,
    ),
    bind(
        RequestTab,
        &[ch('G'), key(KeyCode::End)],
        A::Bottom,
        "Last row",
        None,
    ),
    bind(
        RequestTab,
        &[key(KeyCode::PageDown)],
        A::PageDown,
        "Down 10 rows",
        None,
    ),
    bind(
        RequestTab,
        &[key(KeyCode::PageUp)],
        A::PageUp,
        "Up 10 rows",
        None,
    ),
    bind(
        RequestTab,
        &[key(KeyCode::Enter), ch('e')],
        A::EditRow,
        "Edit the row (the body opens an editor)",
        Some("edit"),
    ),
    bind(
        RequestTab,
        &[ch('a')],
        A::AddRow,
        "Add to this section",
        Some("add"),
    ),
    bind(
        RequestTab,
        &[ch('d'), key(KeyCode::Delete)],
        A::Remove,
        "Delete the row",
        Some("delete"),
    ),
    bind(
        RequestTab,
        &[ch('t')],
        A::CycleBodyKind,
        "Body type: none → json → text → form",
        Some("body type"),
    ),
    bind(
        RowEdit,
        &[key(KeyCode::Down)],
        A::Down,
        "Next suggestion (header names and values)",
        None,
    ),
    bind(
        RowEdit,
        &[key(KeyCode::Up)],
        A::Up,
        "Previous suggestion",
        None,
    ),
    bind(
        RowEdit,
        &[key(KeyCode::Enter)],
        A::Confirm,
        "Apply (on a new name: go to the value)",
        Some("apply"),
    ),
    bind(
        RowEdit,
        &[key(KeyCode::Tab), key(KeyCode::BackTab)],
        A::FocusNext,
        "Switch between name and value",
        Some("name/value"),
    ),
    bind(
        RowEdit,
        &[key(KeyCode::Esc)],
        A::Cancel,
        "Cancel",
        Some("cancel"),
    ),
    bind(
        BodyEdit,
        &[key(KeyCode::Esc)],
        A::StopEdit,
        "Done (checks JSON; twice discards)",
        Some("done"),
    ),
    bind(
        UrlEdit,
        &[key(KeyCode::Enter)],
        A::Send,
        "Fetch with the edited URL",
        Some("fetch"),
    ),
    bind(
        UrlEdit,
        &[key(KeyCode::Esc)],
        A::StopEdit,
        "Done without fetching (the change is kept)",
        Some("done"),
    ),
    bind(
        ListFilter,
        &[key(KeyCode::Enter)],
        A::Confirm,
        "Keep the filter",
        Some("keep"),
    ),
    bind(
        ListFilter,
        &[key(KeyCode::Down)],
        A::Down,
        "Next match",
        None,
    ),
    bind(
        ListFilter,
        &[key(KeyCode::Up)],
        A::Up,
        "Previous match",
        None,
    ),
    bind(
        ListFilter,
        &[key(KeyCode::Backspace)],
        A::DeleteChar,
        "Delete a character",
        None,
    ),
    bind(
        ListFilter,
        &[key(KeyCode::Esc)],
        A::Cancel,
        "Clear the filter",
        Some("clear"),
    ),
    bind(
        Search,
        &[key(KeyCode::Enter)],
        A::Confirm,
        "Keep the search (n / N to move)",
        Some("done"),
    ),
    bind(
        Search,
        &[key(KeyCode::Backspace)],
        A::DeleteChar,
        "Delete a character",
        None,
    ),
    bind(
        Search,
        &[key(KeyCode::Esc)],
        A::Cancel,
        "Cancel the search",
        Some("cancel"),
    ),
    bind(
        ProjectForm,
        &[key(KeyCode::Enter)],
        A::Confirm,
        "Create (or import)",
        Some("create"),
    ),
    bind(
        ProjectForm,
        &[
            key(KeyCode::Tab),
            key(KeyCode::Down),
            key(KeyCode::BackTab),
            key(KeyCode::Up),
        ],
        A::FocusNext,
        "Switch between name and import",
        Some("next field"),
    ),
    bind(
        ProjectForm,
        &[key(KeyCode::Esc)],
        A::Cancel,
        "Cancel",
        Some("cancel"),
    ),
    bind(
        ConfirmDelete,
        &[ch('y'), key(KeyCode::Enter)],
        A::Confirm,
        "Delete",
        Some("delete"),
    ),
    bind(
        ConfirmDelete,
        &[ch('n'), key(KeyCode::Esc)],
        A::Cancel,
        "Keep it",
        Some("keep"),
    ),
    bind(
        ConfirmQuit,
        &[ch('s'), key(KeyCode::Enter)],
        A::Confirm,
        "Save all and quit",
        Some("save & quit"),
    ),
    bind(
        ConfirmQuit,
        &[ch('d')],
        A::DiscardAndQuit,
        "Discard the changes and quit",
        Some("discard & quit"),
    ),
    bind(
        ConfirmQuit,
        &[key(KeyCode::Esc)],
        A::Cancel,
        "Go back",
        Some("back"),
    ),
    bind(
        Form,
        &[key(KeyCode::Enter)],
        A::Confirm,
        "Create / apply",
        Some("save"),
    ),
    bind(
        Form,
        &[key(KeyCode::Tab), key(KeyCode::Down)],
        A::FocusNext,
        "Next field",
        Some("next field"),
    ),
    bind(
        Form,
        &[key(KeyCode::BackTab), key(KeyCode::Up)],
        A::FocusPrev,
        "Previous field",
        None,
    ),
    bind(
        Form,
        &[key(KeyCode::Left)],
        A::ScrollLeft,
        "Method: previous (or move the cursor)",
        None,
    ),
    bind(
        Form,
        &[key(KeyCode::Right)],
        A::ScrollRight,
        "Method: next (or move the cursor)",
        Some("method"),
    ),
    bind(
        Form,
        &[key(KeyCode::Esc)],
        A::Cancel,
        "Cancel",
        Some("cancel"),
    ),
    bind(
        Vars,
        &[ch('j'), key(KeyCode::Down)],
        A::Down,
        "Next variable",
        None,
    ),
    bind(
        Vars,
        &[ch('k'), key(KeyCode::Up)],
        A::Up,
        "Previous variable",
        None,
    ),
    bind(
        Vars,
        &[key(KeyCode::Enter), ch('e')],
        A::Confirm,
        "Set the value (saved to the env file)",
        Some("set"),
    ),
    bind(
        Vars,
        &[ch('a'), ctrl('n')],
        A::Create,
        "Add a variable",
        Some("add"),
    ),
    bind(
        Vars,
        &[ch('d'), key(KeyCode::Delete)],
        A::Remove,
        "Remove the value",
        Some("remove"),
    ),
    bind(
        Vars,
        &[key(KeyCode::Esc), ch('q'), ch('v')],
        A::Cancel,
        "Close",
        Some("close"),
    ),
    bind(
        VarEdit,
        &[key(KeyCode::Enter)],
        A::Confirm,
        "Save",
        Some("save"),
    ),
    bind(
        VarEdit,
        &[key(KeyCode::Tab), key(KeyCode::BackTab)],
        A::FocusNext,
        "Switch between name and value",
        None,
    ),
    bind(
        VarEdit,
        &[key(KeyCode::Backspace)],
        A::DeleteChar,
        "Delete a character",
        None,
    ),
    bind(
        VarEdit,
        &[key(KeyCode::Esc)],
        A::Cancel,
        "Cancel",
        Some("cancel"),
    ),
    bind(
        Help,
        &[ch('j'), key(KeyCode::Down)],
        A::Down,
        "Scroll down",
        None,
    ),
    bind(Help, &[ch('k'), key(KeyCode::Up)], A::Up, "Scroll up", None),
    bind(
        Help,
        &[key(KeyCode::Esc), ch('q'), ch('?')],
        A::Cancel,
        "Close help",
        Some("close"),
    ),
];

/// The contexts in effect, highest priority first.
pub fn active_contexts(state: &AppState) -> Vec<Ctx> {
    match &state.modal {
        Some(Modal::Picker(_)) => vec![Picker, Global],
        Some(Modal::Input(_)) => vec![Input, Global],
        Some(Modal::RequestForm(_)) => vec![Form, Global],
        Some(Modal::ConfirmQuit { .. }) => vec![ConfirmQuit, Global],
        Some(Modal::ProjectForm(_)) => vec![ProjectForm, Global],
        Some(Modal::ConfirmDelete { .. }) => vec![ConfirmDelete, Global],
        Some(Modal::Variables(v)) if v.edit.is_some() => vec![VarEdit, Global],
        Some(Modal::Variables(_)) => vec![Vars, Global],
        Some(Modal::Help { .. }) => vec![Help, Global],
        None if state.url_edit.is_some() => vec![UrlEdit, Global],
        None if state.search.as_ref().is_some_and(|s| s.editing) => vec![Search, Global],
        None if state.list_filter.as_ref().is_some_and(|f| f.editing) => {
            vec![ListFilter, Global]
        }
        None if state.body_edit.is_some() => vec![BodyEdit, Global],
        None if state.row_edit.is_some() => vec![RowEdit, Global],
        None if state.zoom => vec![Zoom, Global],
        None => {
            let mut ctxs = vec![Global];
            if state.focus == Focus::Main && state.main_tab == MainTab::Request {
                ctxs.push(RequestTab);
            }
            ctxs.push(match state.focus {
                Focus::Sidebar => Sidebar,
                Focus::Main => Main,
            });
            if state.workspace.projects.is_empty() {
                ctxs.push(Empty);
            }
            ctxs.push(Nav);
            ctxs
        }
    }
}

pub fn map(state: &AppState, ev: &KeyEvent) -> Option<Action> {
    active_contexts(state).into_iter().find_map(|ctx| {
        BINDINGS
            .iter()
            .find(|b| b.ctx == ctx && b.keys.iter().any(|k| k.matches(ev)))
            .map(|b| b.action)
    })
}

/// Status-bar hints as `(key, hint)` pairs: context-specific ones first, then
/// global ones.
/// Status-bar hints as `(key, hint)` pairs.
///
/// While a popup or a field has the keyboard, they are that context's keys. In
/// plain navigation they are only the keys that work everywhere; each pane shows
/// its own keys in its footer ([`pane_hints`]).
pub fn hints(state: &AppState) -> Vec<(String, &'static str)> {
    let ctxs = active_contexts(state);
    if ctxs.contains(&Nav) {
        let mut out = Vec::new();
        if state.workspace.projects.is_empty() {
            out.extend(item(Empty, A::NewProject, "new project"));
        }
        out.extend(item(Nav, A::FocusNext, "focus"));
        out.extend(item(Nav, A::OpenVariables, "vars"));
        out.extend(item(Nav, A::Save, "save"));
        out.extend(item(Nav, A::OpenPicker(PickerKind::Project), "project"));
        out.extend(item(Nav, A::OpenPicker(PickerKind::Env), "env"));
        out.extend(item(Nav, A::Help, "help"));
        out.extend(item(Nav, A::Quit, "quit"));
        return out;
    }
    // A popup or a field: only its own keys. The single-key shortcuts don't apply
    // while typing, and their Ctrl+ versions are left to the help screen.
    ctxs.iter()
        .filter(|c| **c != Global)
        .flat_map(|ctx| BINDINGS.iter().filter(move |b| b.ctx == *ctx))
        .filter_map(|b| b.hint.map(|h| (b.keys[0].short_label(), h)))
        .collect()
}

/// True in plain navigation: no popup open and no field taking the keyboard.
pub fn navigating(state: &AppState) -> bool {
    active_contexts(state).contains(&Nav)
}

/// The panes that show their own keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    /// The request list.
    Requests,
    /// The main pane in the request view.
    Request,
    /// The main pane in the response view.
    Response,
}

/// The key bound to `action` in `ctx`, as a hint item.
fn item(ctx: Ctx, action: Action, hint: &'static str) -> Option<(String, &'static str)> {
    BINDINGS
        .iter()
        .find(|b| b.ctx == ctx && b.action == action)
        .map(|b| (b.keys[0].short_label(), hint))
}

/// Keys for a pane's footer: only those that act on that pane, plus running and
/// switching views. Some depend on the state (cancel while running, revert with
/// unsaved changes, next match while searching).
pub fn pane_hints(state: &AppState, pane: Pane) -> Vec<(String, &'static str)> {
    let name = state.selected_name();
    let running = name.is_some_and(|n| state.runs.active.contains_key(n));
    let modified = name.is_some_and(|n| state.is_modified(n));
    let has_response = name.is_some_and(|n| state.runs.latest(n).is_some());
    let mut out: Vec<Option<(String, &'static str)>> = Vec::new();
    // Fetch first: it's the most used key.
    if name.is_some() {
        out.push(item(Nav, A::Send, "fetch"));
    }
    match pane {
        Pane::Requests => {
            out.push(item(Sidebar, A::AddRequest, "add"));
            if name.is_some() {
                out.push(item(Sidebar, A::EditRequest, "edit"));
                out.push(item(Sidebar, A::DuplicateRequest, "copy"));
                out.push(item(Sidebar, A::DeleteRequest, "delete"));
            }
        }
        Pane::Request => {
            out.push(item(RequestTab, A::EditRow, "edit"));
            out.push(item(RequestTab, A::AddRow, "add"));
            out.push(item(RequestTab, A::Remove, "delete"));
            out.push(item(RequestTab, A::CycleBodyKind, "body type"));
        }
        Pane::Response if has_response => {
            out.push(item(Main, A::ToggleTable, "table"));
            out.push(item(Nav, A::Copy, "copy"));
            out.push(item(Nav, A::ToggleZoom, "zoom"));
            out.push(item(Nav, A::ToggleHeaders, "headers"));
        }
        Pane::Response => {}
    }
    if name.is_some() {
        out.push(item(Nav, A::EditUrl, "url"));
        out.push(item(Nav, A::ToggleView, "req/res"));
    }
    if running {
        out.push(item(Nav, A::CancelRun, "cancel"));
    }
    if modified {
        out.push(item(Nav, A::Revert, "revert"));
    }
    // Search last.
    match pane {
        Pane::Requests => {
            out.push(item(Sidebar, A::StartFilter, "search"));
            if state.list_filter.is_some() {
                out.push(item(Sidebar, A::Back, "clear"));
            }
        }
        Pane::Response if has_response => {
            out.push(item(Main, A::StartSearch, "search"));
            if state.search.is_some() {
                out.push(item(Main, A::SearchNext, "next"));
            }
        }
        _ => {}
    }
    out.into_iter().flatten().collect()
}

/// A Help section: a context and its `(keys, help)` rows.
pub type HelpSection = (Ctx, Vec<(String, &'static str)>);

/// Every binding grouped by context, for the Help modal, as two columns.
pub fn help_columns() -> [Vec<HelpSection>; 2] {
    [
        help_sections(&[Global, Nav, Sidebar, Main, RequestTab, RowEdit, BodyEdit]),
        help_sections(&[
            UrlEdit,
            ListFilter,
            Search,
            Zoom,
            Form,
            ProjectForm,
            ConfirmDelete,
            ConfirmQuit,
            Picker,
            Input,
            Vars,
            VarEdit,
            Empty,
        ]),
    ]
}

fn help_sections(ctxs: &[Ctx]) -> Vec<HelpSection> {
    ctxs.iter()
        .copied()
        .map(|ctx| {
            let rows = BINDINGS
                .iter()
                .filter(|b| b.ctx == ctx)
                .map(|b| {
                    let keys: Vec<_> = b.keys.iter().map(Key::label).collect();
                    (keys.join(" / "), b.help)
                })
                .collect();
            (ctx, rows)
        })
        .collect()
}
