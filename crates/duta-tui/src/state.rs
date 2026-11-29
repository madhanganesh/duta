//! Application state. It is owned exclusively by the UI loop.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use duta_core::HttpError;
use duta_core::http::Response;
use duta_core::model::{Project, RequestSlot, RequestSpec, Workspace};
use duta_core::vars::{EffectiveVar, RuntimeVars};
use ratatui::text::Line;

/// Which pane has keyboard focus.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    Sidebar,
    Main,
}

/// Which view the main pane shows. `r` runs the request and shows the response;
/// in the response, `r` goes back to the request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MainTab {
    Response,
    #[default]
    Request,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerKind {
    Project,
    Env,
}

/// A row in a picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerRow {
    Item(String),
    /// `+ Create "<name>"`, shown when the filter matches nothing.
    Create(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picker {
    pub kind: PickerKind,
    pub items: Vec<String>,
    pub current: Option<String>,
    pub filter: String,
    /// Index into [`Picker::rows`].
    pub selected: usize,
}

impl Picker {
    pub fn new(kind: PickerKind, items: Vec<String>, current: Option<String>) -> Self {
        let selected = current
            .as_ref()
            .and_then(|c| items.iter().position(|i| i == c))
            .unwrap_or(0);
        Self {
            kind,
            items,
            current,
            filter: String::new(),
            selected,
        }
    }

    /// Items matching the filter (case-insensitive substring), or a single create
    /// row if nothing matches.
    pub fn rows(&self) -> Vec<PickerRow> {
        let needle = self.filter.to_lowercase();
        let rows: Vec<_> = self
            .items
            .iter()
            .filter(|i| i.to_lowercase().contains(&needle))
            .map(|i| PickerRow::Item(i.clone()))
            .collect();
        if rows.is_empty() && !self.filter.trim().is_empty() {
            vec![PickerRow::Create(self.filter.trim().to_string())]
        } else {
            rows
        }
    }

    pub fn selected_row(&self) -> Option<PickerRow> {
        self.rows().into_iter().nth(self.selected)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputPurpose {
    NewEnv,
}

/// A field of the new-project form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectField {
    Name,
    Import,
}

/// The new-project form: a name, and optionally Postman exports to import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectForm {
    pub name: LineEdit,
    /// A Postman collection file, or a folder with a collection and environment
    /// exports. Several paths may be separated by commas.
    pub import: LineEdit,
    pub field: ProjectField,
    pub error: Option<String>,
}

/// A field of the request form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormField {
    Name,
    Method,
    Url,
}

/// The form for a new request (`a`) or for an existing one's name, method and URL
/// (`e`). Pasting a `curl …` command into it fills it in.
#[derive(Debug, Clone, PartialEq)]
pub struct RequestForm {
    /// The request being edited; `None` for a new one.
    pub original: Option<String>,
    pub name: LineEdit,
    pub method: duta_core::model::Method,
    pub url: LineEdit,
    pub field: FormField,
    pub error: Option<String>,
    /// A pasted cURL command: its headers, body and timeout go into the request;
    /// method and URL are taken from the form fields, which it filled in.
    pub curl: Option<Box<duta_core::import::curl::CurlRequest>>,
    /// Duplicating: the request copied from. The new request starts as its spec
    /// (unsaved changes included), with the form's name, method and URL.
    pub copy_of: Option<String>,
}

/// A one-line text prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub purpose: InputPurpose,
    pub value: String,
    pub error: Option<String>,
}

/// Which field of a variable edit has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarField {
    Name,
    Value,
}

/// Setting a runtime value in the Variables panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarEdit {
    pub name: String,
    pub value: String,
    /// A new variable: the name is editable too.
    pub new: bool,
    pub field: VarField,
    pub error: Option<String>,
}

/// The Variables panel: every variable in scope for the current env.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarsModal {
    /// A snapshot, rebuilt after each change.
    pub rows: Vec<EffectiveVar>,
    pub selected: usize,
    pub edit: Option<VarEdit>,
}

impl VarsModal {
    pub fn selected_row(&self) -> Option<&EffectiveVar> {
        self.rows.get(self.selected)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Modal {
    Picker(Picker),
    Input(Input),
    Variables(VarsModal),
    RequestForm(RequestForm),
    ProjectForm(ProjectForm),
    /// Deleting a request: yes or no.
    ConfirmDelete {
        name: String,
        file: PathBuf,
    },
    /// Quitting with unsaved changes: save all, discard, or go back.
    ConfirmQuit {
        names: Vec<String>,
    },
    Help {
        scroll: u16,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Level {
    #[default]
    Info,
    Ok,
    Warn,
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    pub text: String,
    pub level: Level,
}

/// What to reselect once a project (re)load finishes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pending {
    pub env: Option<String>,
    pub request: Option<String>,
    /// The status to show once loaded, instead of "Reloaded …".
    pub status: Option<(Level, String)>,
}

/// A one-line text editor (the URL field). `cursor` counts characters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineEdit {
    pub text: String,
    pub cursor: usize,
}

impl LineEdit {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            cursor: text.chars().count(),
        }
    }

    fn byte(&self, char_idx: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_idx)
            .map_or(self.text.len(), |(i, _)| i)
    }

    pub fn insert(&mut self, s: &str) {
        let at = self.byte(self.cursor);
        self.text.insert_str(at, s);
        self.cursor += s.chars().count();
    }

    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            let at = self.byte(self.cursor);
            self.text.remove(at);
        }
    }

    pub fn delete(&mut self) {
        if self.cursor < self.text.chars().count() {
            let at = self.byte(self.cursor);
            self.text.remove(at);
        }
    }

    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.text.chars().count());
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.text.chars().count();
    }

    /// Deletes everything before the cursor (`Ctrl+U`).
    pub fn clear_to_start(&mut self) {
        let at = self.byte(self.cursor);
        self.text.drain(..at);
        self.cursor = 0;
    }
}

/// Identifies one send of a request.
pub type RunId = u64;

/// How many past runs are kept per request.
pub const HISTORY_LEN: usize = 10;

/// A list section of the Request tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Query,
    Headers,
    /// Fields of a form body.
    Form,
    Capture,
}

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::Query => "Query",
            Section::Headers => "Headers",
            Section::Form => "Form fields",
            Section::Capture => "Capture",
        }
    }

    /// What `a` adds: "header", "query parameter"…
    pub fn noun(self) -> &'static str {
        match self {
            Section::Query => "query parameter",
            Section::Headers => "header",
            Section::Form => "form field",
            Section::Capture => "capture",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Description,
    Timeout,
}

/// A selectable row of the Request tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReqRow {
    /// The `n`th entry of a section.
    Item(Section, usize),
    /// `+ add …` at the end of a section.
    Add(Section),
    /// `Body · json`: `t` or `Enter` changes the type.
    BodyKind,
    /// The JSON or text body: `Enter` opens the editor.
    BodyText,
    Setting(Setting),
}

/// The rows of the Request tab for `spec`, in display order.
pub fn request_rows(spec: &RequestSpec) -> Vec<ReqRow> {
    use duta_core::model::Body;
    let mut rows = Vec::new();
    let section = |rows: &mut Vec<ReqRow>, s: Section, n: usize| {
        rows.extend((0..n).map(|i| ReqRow::Item(s, i)));
        rows.push(ReqRow::Add(s));
    };
    section(&mut rows, Section::Query, spec.query.len());
    section(&mut rows, Section::Headers, spec.headers.len());
    rows.push(ReqRow::BodyKind);
    match &spec.body {
        Some(Body::Json(_)) | Some(Body::Text(_)) => rows.push(ReqRow::BodyText),
        Some(Body::Form(form)) => section(&mut rows, Section::Form, form.len()),
        None => {}
    }
    section(&mut rows, Section::Capture, spec.capture.len());
    rows.push(ReqRow::Setting(Setting::Description));
    rows.push(ReqRow::Setting(Setting::Timeout));
    rows
}

/// Editing one row of the Request tab in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowEdit {
    /// The row being edited; `Add(_)` for a new entry.
    pub row: ReqRow,
    pub key: LineEdit,
    pub value: LineEdit,
    pub field: VarField,
    pub error: Option<String>,
    /// The highlighted suggestion (header names and values), if any.
    pub pick: Option<usize>,
}

impl RowEdit {
    /// Settings have a value only.
    pub fn has_key(&self) -> bool {
        !matches!(self.row, ReqRow::Setting(_))
    }

    pub fn active(&mut self) -> &mut LineEdit {
        match self.field {
            VarField::Name => &mut self.key,
            VarField::Value => &mut self.value,
        }
    }
}

/// The multi-line body editor (JSON or text).
#[derive(Debug, Clone)]
pub struct BodyEdit {
    pub area: ratatui_textarea::TextArea<'static>,
    pub json: bool,
    /// Why the text can't be applied (invalid JSON).
    pub error: Option<String>,
    /// Set after `Esc` hit an error; another `Esc` discards the edits.
    pub discard_armed: bool,
}

/// Filtering the request list (`/` in the list).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListFilter {
    pub query: String,
    /// The prompt has the keyboard.
    pub editing: bool,
}

/// Searching the response pane.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Search {
    pub query: String,
    /// The prompt has the keyboard.
    pub editing: bool,
    /// The current match: line index (in the pane's lines) and character column.
    pub current: Option<(usize, usize)>,
    /// 1-based position of `current` among all matches, and the total.
    pub position: usize,
    pub total: usize,
}

impl Search {
    /// Smart case: case-insensitive unless the query has an upper-case letter.
    pub fn case_sensitive(&self) -> bool {
        self.query.chars().any(char::is_uppercase)
    }
}

/// Character ranges of `query` in `text`.
pub fn find_all(text: &str, query: &str, case_sensitive: bool) -> Vec<(usize, usize)> {
    let fold = |c: char| {
        if case_sensitive {
            c
        } else {
            c.to_lowercase().next().unwrap_or(c)
        }
    };
    let hay: Vec<char> = text.chars().map(fold).collect();
    let needle: Vec<char> = query.chars().map(fold).collect();
    if needle.is_empty() || needle.len() > hay.len() {
        return vec![];
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i + needle.len() <= hay.len() {
        if hay[i..i + needle.len()] == needle[..] {
            out.push((i, i + needle.len()));
            i += needle.len();
        } else {
            i += 1;
        }
    }
    out
}

/// A request that is in flight.
#[derive(Debug, Clone)]
pub struct ActiveRun {
    pub run: RunId,
    pub started: Instant,
    /// `GET https://…` with secrets masked.
    pub summary: String,
}

/// A finished run.
#[derive(Debug, Clone)]
pub struct RunRecord {
    pub run: RunId,
    pub summary: String,
    pub outcome: Result<Response, HttpError>,
    /// The body, formatted and highlighted once when the response arrives.
    pub body_lines: Vec<Line<'static>>,
    /// The body as a table, if it is JSON that tabulates (`t`).
    pub table: Option<crate::view::table::Table>,
    pub table_lines: Vec<Line<'static>>,
    pub captured: Vec<(String, serde_json::Value)>,
    pub capture_errors: Vec<String>,
}

#[derive(Debug, Default)]
pub struct RunState {
    /// Request name → its in-flight run.
    pub active: HashMap<String, ActiveRun>,
    /// Request name → finished runs, newest first, at most [`HISTORY_LEN`].
    pub history: HashMap<String, VecDeque<RunRecord>>,
    next_id: RunId,
}

impl RunState {
    pub fn next_id(&mut self) -> RunId {
        self.next_id += 1;
        self.next_id
    }

    pub fn latest(&self, request: &str) -> Option<&RunRecord> {
        self.history.get(request)?.front()
    }

    pub fn push(&mut self, request: &str, record: RunRecord) {
        let runs = self.history.entry(request.to_owned()).or_default();
        runs.push_front(record);
        runs.truncate(HISTORY_LEN);
    }
}

#[derive(Debug)]
pub struct AppState {
    pub workspace: Workspace,
    pub project: Option<Project>,
    pub env: Option<String>,
    /// Index into `project.requests`.
    pub selected: usize,
    pub focus: Focus,
    pub main_tab: MainTab,
    pub main_scroll: u16,
    /// Show response headers above the body (`H`).
    pub show_headers: bool,
    /// The response body fills the screen (`z`), so the terminal's own mouse
    /// selection picks up only the body.
    pub zoom: bool,
    /// Show JSON bodies as a table (`t`).
    pub table_view: bool,
    /// Horizontal scroll of the table view, in columns of text.
    pub table_x: u16,
    /// Text search in the response pane (`/`).
    pub search: Option<Search>,
    /// The request list filter (`/` in the list).
    pub list_filter: Option<ListFilter>,
    /// The selected row of the Request tab (index into [`request_rows`]).
    pub req_cursor: usize,
    /// A Request tab row being edited.
    pub row_edit: Option<RowEdit>,
    /// The body editor, while open.
    pub body_edit: Option<BodyEdit>,
    /// The terminal size (width, height), from startup and resize events. (0, 0)
    /// when unknown, e.g. in tests.
    pub size: (u16, u16),
    pub runs: RunState,
    /// Runtime variables (captures) per env name. In memory only.
    pub runtime: HashMap<String, RuntimeVars>,
    /// The time of the latest tick, for elapsed timers. Kept in the state so that
    /// `view` stays pure.
    pub now: Instant,
    /// Counts ticks while requests are in flight, for spinners.
    pub ticks: u64,
    /// The URL field while it has the keyboard (`i`).
    pub url_edit: Option<LineEdit>,
    /// Unsaved edits, per request name. Sending uses these; `Ctrl+S` writes them.
    pub drafts: HashMap<String, RequestSpec>,
    /// Requests still being saved by "save all and quit"; duta quits when the last
    /// one is written.
    pub quitting: Option<std::collections::BTreeSet<String>>,
    pub modal: Option<Modal>,
    pub status: Status,
    /// The project directory being loaded. Load results for other directories are
    /// stale and ignored.
    pub loading: Option<PathBuf>,
    pub pending: Pending,
    /// Set when the screen needs redrawing. The loop clears it after drawing.
    pub dirty: bool,
}

impl AppState {
    pub fn new(workspace: Workspace) -> Self {
        Self {
            workspace,
            project: None,
            env: None,
            selected: 0,
            focus: Focus::default(),
            main_tab: MainTab::default(),
            main_scroll: 0,
            show_headers: false,
            zoom: false,
            table_view: false,
            table_x: 0,
            search: None,
            list_filter: None,
            req_cursor: 0,
            row_edit: None,
            body_edit: None,
            size: (0, 0),
            runs: RunState::default(),
            runtime: HashMap::new(),
            now: Instant::now(),
            ticks: 0,
            url_edit: None,
            drafts: HashMap::new(),
            quitting: None,
            modal: None,
            status: Status::default(),
            loading: None,
            pending: Pending::default(),
            dirty: true,
        }
    }

    /// Makes `project` current. Picks the env (`env` if it exists, else the
    /// project default) and the selected request (`request` by name, else the first).
    pub fn install_project(&mut self, project: Project, env: Option<&str>, request: Option<&str>) {
        self.env = env
            .filter(|e| project.envs.contains_key(*e))
            .or(project.default_env())
            .map(str::to_owned);
        self.selected = request.and_then(|r| project.request_index(r)).unwrap_or(0);
        self.main_scroll = 0;
        self.project = Some(project);
    }

    /// The view to show for the selected request: its last response if it has one
    /// (or is running), otherwise the request.
    pub fn show_default_view(&mut self) {
        let has_response = self
            .selected_name()
            .is_some_and(|n| self.runs.latest(n).is_some() || self.runs.active.contains_key(n));
        self.main_tab = if has_response {
            MainTab::Response
        } else {
            MainTab::Request
        };
        self.main_scroll = 0;
        self.req_cursor = 0;
    }

    pub fn selected_slot(&self) -> Option<&RequestSlot> {
        self.project.as_ref()?.requests.get(self.selected)
    }

    /// The request as it will be sent: the draft if there is one, else the file.
    pub fn spec_of(&self, name: &str) -> Option<&RequestSpec> {
        self.drafts.get(name).or_else(|| {
            self.project
                .as_ref()?
                .requests
                .iter()
                .find(|r| r.name() == name)?
                .spec()
        })
    }

    pub fn selected_spec(&self) -> Option<&RequestSpec> {
        self.spec_of(self.selected_name()?)
    }

    /// True if `name` has a draft that differs from its file.
    pub fn is_modified(&self, name: &str) -> bool {
        let base = self
            .project
            .as_ref()
            .and_then(|p| p.requests.iter().find(|r| r.name() == name))
            .and_then(RequestSlot::spec);
        self.drafts.get(name).is_some_and(|d| Some(d) != base)
    }

    /// Names of requests with unsaved changes, in sidebar order.
    pub fn modified(&self) -> Vec<String> {
        self.project
            .iter()
            .flat_map(|p| &p.requests)
            .map(|r| r.name().to_owned())
            .filter(|n| self.is_modified(n))
            .collect()
    }

    /// Indices of the requests the list shows: all of them, or those whose name,
    /// method or URL contains the filter (case-insensitive).
    pub fn visible_requests(&self) -> Vec<usize> {
        let Some(project) = &self.project else {
            return vec![];
        };
        let needle = self
            .list_filter
            .as_ref()
            .map(|f| f.query.trim().to_lowercase())
            .unwrap_or_default();
        project
            .requests
            .iter()
            .enumerate()
            .filter(|(_, slot)| {
                if needle.is_empty() {
                    return true;
                }
                let name = slot.name();
                let (method, url) = self
                    .spec_of(name)
                    .map(|s| (s.method.as_str(), s.url.to_lowercase()))
                    .unwrap_or_default();
                name.to_lowercase().contains(&needle)
                    || method.to_lowercase().contains(&needle)
                    || url.contains(&needle)
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn selected_name(&self) -> Option<&str> {
        self.selected_slot().map(RequestSlot::name)
    }

    /// The runtime variables of the current env.
    pub fn runtime_vars(&self) -> Option<&RuntimeVars> {
        self.runtime.get(self.env.as_deref().unwrap_or(""))
    }

    pub fn runtime_vars_mut(&mut self) -> &mut RuntimeVars {
        let env = self.env.clone().unwrap_or_default();
        self.runtime.entry(env).or_default()
    }

    /// Rows of text the response pane shows, if the terminal size is known.
    pub fn pane_height(&self) -> Option<usize> {
        let h = self.size.1 as usize;
        // Full-screen: all but the status line. Otherwise minus the top bar (3),
        // the request line (3), the pane's borders (2) and the status line (1).
        // The focused main pane also has a one-line key footer.
        let footer = usize::from(self.focus == Focus::Main && self.modal.is_none());
        let rows = if self.zoom {
            h.checked_sub(1)?
        } else {
            h.checked_sub(9 + footer)?
        };
        (rows > 0).then_some(rows)
    }

    /// How long an in-flight run has been going, as of the last tick.
    pub fn elapsed(&self, run: &ActiveRun) -> Duration {
        self.now.saturating_duration_since(run.started)
    }

    pub fn set_status(&mut self, level: Level, text: impl Into<String>) {
        self.status = Status {
            text: text.into(),
            level,
        };
    }
}
