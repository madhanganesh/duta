//! Actions: what a key means, independent of which key it is. The keymap turns
//! keys into actions, and later the AI agent will drive the app through the same
//! actions.

use crate::state::PickerKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Quit,
    Help,
    OpenPicker(PickerKind),
    NewProject,
    FocusNext,
    FocusPrev,
    Up,
    Down,
    PageUp,
    PageDown,
    Top,
    Bottom,
    /// Enter on a list item.
    Select,
    /// `r`: switch between the request and response views. Never runs.
    ToggleView,
    /// Send the selected request.
    Send,
    /// Cancel the selected request's in-flight run.
    CancelRun,
    /// Show or hide response headers.
    ToggleHeaders,
    /// Open the Variables panel.
    OpenVariables,
    /// Remove the selected item (a runtime variable).
    Remove,
    /// Quit without saving (from the quit prompt).
    DiscardAndQuit,
    /// Add a request (the request form).
    AddRequest,
    /// Edit the selected request's name, method and URL (the request form).
    EditRequest,
    /// Delete the selected request (asks first).
    DeleteRequest,
    /// Duplicate the selected request (the request form, pre-filled).
    DuplicateRequest,
    /// `i`: edit the URL in place, cursor at the end.
    EditUrl,
    /// Leave the URL field or the body editor (`Enter` / `Esc`).
    StopEdit,
    /// Save the selected request.
    Save,
    /// Throw away the selected request's unsaved changes.
    Revert,
    /// Open the selected request's file in `$EDITOR`.
    OpenEditor,
    /// Show the response body full-screen, or go back.
    ToggleZoom,
    /// Copy the response body to the clipboard.
    Copy,
    /// Start typing a search in the response pane.
    StartSearch,
    /// Start typing a filter for the request list.
    StartFilter,
    SearchNext,
    SearchPrev,
    /// Toggle the table view of a JSON response.
    ToggleTable,
    /// Scroll the table view sideways.
    ScrollLeft,
    ScrollRight,
    /// Edit the selected Request tab row (or open the body editor).
    EditRow,
    /// Add a row to the selected Request tab section.
    AddRow,
    /// Cycle the body type: none → json → text → form.
    CycleBodyKind,
    /// `Esc` in the main pane: clear the search, else back to the request list.
    Back,
    /// Enter inside a modal.
    Confirm,
    /// Esc inside a modal.
    Cancel,
    /// Ctrl+N inside a picker: create a new project or env.
    Create,
    /// Backspace inside a text field.
    DeleteChar,
}
