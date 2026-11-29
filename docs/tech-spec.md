# duta — Technical Specification

> **duta** (दूत, Sanskrit for *messenger*): a terminal API client in the spirit of
> Postman, with a built-in AI chat that can run and chain requests.

| | |
|---|---|
| Status | **v0.1.0 released.** M0–M3 done; parts of M4 and a Postman / OpenAPI import were pulled forward (see the notes under each milestone in §28, which also record where the app differs from this design). The AI chat (M5) and later milestones are not started. |
| UX reference | [`docs/ux/main.png`](ux/main.png) |
| Language | Rust (edition 2024) |

---

## Part 1 — High-Level Design

### 1. Goals and non-goals

**Goals**

1. A fast, keyboard-driven TUI for organising, editing and sending HTTP requests.
2. Collections and environments stored as **plain, human-readable YAML** files that
   are friendly to git diffs and code review.
3. `{{variable}}` templating with per-environment values and values captured at
   runtime from responses (e.g. `auth` → `token` → `get_todos`).
4. An **AI chat** that understands the open project and can list, run and chain
   requests using the same engine the user drives by hand.
5. A UI-free core (`duta-core`) that later powers a headless CLI and an MCP server.

**Non-goals (v1)**

- GraphQL, WebSocket, gRPC, SSE. Only plain HTTP/1.1 and HTTP/2 via reqwest.
- Cloud sync, team workspaces, accounts.
- Full Postman feature parity: pre-request scripts, test scripts, mock servers.
- Mouse-first interaction. Mouse support may come later; keyboard comes first.

### 2. Concepts and glossary

| Term | Meaning | In the sketch |
|---|---|---|
| **Workspace** | A root directory holding one or more projects. | (implicit) |
| **Project** | A named collection of requests and environments. | `project: todopad ▾` |
| **Environment** | A named set of variable values (`dev`, `staging`, `prod`). | `env: dev ▾` |
| **Variables** | Key/value pairs used as `{{name}}` in requests. | `Variables` button |
| **Request** (RequestSpec) | A saved, templated HTTP request. | `get_todos`, `create_todo`, … |
| **Resolved request** | A request with every `{{var}}` substituted, ready to send. | — |
| **Response** | Status, headers, body, timing and size of one execution. | `Response` tab |
| **Capture** | A rule that extracts a value from a response into a runtime variable. | — |
| **Run** | A single execution of a request, with an id, a result and a timestamp. | `Go` |

### 3. System overview

```
┌──────────────────────────── duta (binary) ─────────────────────────────┐
│                                                                         │
│   crates/duta-tui                                                       │
│   ┌───────────────┐   Event    ┌──────────┐  Effect   ┌──────────────┐  │
│   │ input/tick     │ ─────────▶ │ update() │ ────────▶ │ effect runner│  │
│   │ forwarders     │   (mpsc)   │ AppState │           │ (spawns tasks│  │
│   └───────────────┘            └────┬─────┘           └──────┬───────┘  │
│           ▲                         │ view(&state)           │          │
│           │                         ▼                        │ Event    │
│      crossterm                   ratatui                     │ (mpsc)   │
│                                                              ▼          │
│   ───────────────────────────────────────────────────────────────────  │
│   crates/duta-core   (no UI code, no global state)                     │
│   store (YAML) · vars (resolver) · http (runner) · capture (JSONPath)  │
│   · model (Project, Environment, RequestSpec, Response)                │
└─────────────────────────────────────────────────────────────────────────┘
           later:  crates/duta-cli (headless)   crates/duta-mcp (MCP server)
```

### 4. Workspace (Cargo) layout

```
duta/
├── Cargo.toml              # [workspace], resolver = "3", [workspace.dependencies]
├── crates/
│   ├── duta-core/          # lib: model, store, vars, http, capture, error
│   └── duta-tui/           # bin: `duta`
├── docs/
│   ├── tech-spec.md
│   └── ux/main.png
└── examples/
    └── todopad/            # sample project used in docs and tests
```

The current single-package root `Cargo.toml` and `src/main.rs` become a virtual
workspace manifest. The `src/` directory is removed.

**Dependency ownership**

| Crate | duta-core | duta-tui |
|---|---|---|
| tokio | ✓ (rt, time) | ✓ (full, incl. mpsc, macros) |
| reqwest 0.13 (`rustls`, `http2`, `json`, `form`, no default features) | ✓ | — |
| serde, serde_json, serde_yaml | ✓ | ✓ (serde_json for pretty-printing) |
| serde_json_path | ✓ | — |
| thiserror | ✓ | — |
| anyhow | — | ✓ |
| ratatui 0.30, crossterm 0.29 (`event-stream`), ratatui-textarea | — | ✓ |

> Note: `serde_yaml` is archived/unmaintained upstream. It still works fine. If we
> want a maintained drop-in later, `serde_norway` (a fork) is a candidate. The
> store module hides the choice so swapping it is a single-module change.

### 5. On-disk data model

The format is human-first: one file per request, so that git diffs stay small and
merge conflicts stay local.

```
<workspace>/
└── todopad/                     # project directory
    ├── duta.yaml                # project manifest
    ├── envs/
    │   ├── dev.yaml
    │   ├── dev.secret.yaml      # optional, gitignored: secret overrides
    │   └── prod.yaml
    └── requests/
        ├── auth.yaml
        ├── get_todos.yaml
        ├── create_todo.yaml
        └── delete_todo.yaml
```

**Project manifest (`duta.yaml`)**

```yaml
name: todopad
default_env: dev
variables:              # project-level defaults, overridden by env values
  api_version: v1
order: [auth, get_todos, create_todo, delete_todo]   # sidebar order (optional)
```

**Environment (`envs/dev.yaml`)**

```yaml
variables:
  server: localhost:8080
  username: demo
secrets: [password]     # must be supplied by dev.secret.yaml or the process env
```

**Request (`requests/create_todo.yaml`)**

```yaml
name: create_todo
description: Create a todo item
method: POST
url: https://{{server}}/api/{{api_version}}/todos
query:
  notify: "true"
headers:
  Authorization: Bearer {{token}}
  Content-Type: application/json
body:
  json:                 # or: text: "...", or: form: { k: v }
    title: "{{title}}"
    done: false
capture:                # JSONPath (RFC 9535) on the response body → runtime vars
  last_todo_id: $.id
```

`auth.yaml` would capture `token: $.access_token`. After it runs, every later
request that references `{{token}}` resolves automatically.

### 6. Variable resolution

**Syntax**

- `{{name}}` is a user variable.
- `{{$env.NAME}}` reads a process environment variable.
- `{{$uuid}}`, `{{$timestamp}}`, `{{$now_iso}}` are built-in dynamic values.
- `\{{` escapes a literal `{{`.

**Precedence** (highest first)

1. **Runtime** values, captured from responses or set by the AI chat or the
   Variables panel. They live in memory and can optionally be persisted.
2. **Env secrets** (`<env>.secret.yaml`, or a matching process env var).
3. **Environment** variables (`envs/<env>.yaml`).
4. **Project** defaults (`duta.yaml`).

**Rules**

- Resolution covers the URL, query, header names and values, and the body. For JSON
  bodies, substitution happens on string leaves. A leaf that is exactly
  `"{{n}}"` may be typed via `{{n:json}}` so that it inserts a number, bool or object.
- Values may reference other variables. Expansion is recursive with a depth limit
  (8) and cycle detection.
- When variables are missing, resolution returns **all** missing names in a single
  error. The UI highlights them and the AI can ask the user for them.
- Secret values are masked (`••••`) in the UI and are never sent to the LLM.

### 7. duta-core responsibilities

| Module | Responsibility |
|---|---|
| `model` | `Project`, `Environment`, `RequestSpec`, `Body`, `Method`, `Response`, `RunId`. All serde types. |
| `store` | Discover a workspace, load and save projects, envs and requests. Validate them and report errors with file and field. |
| `vars` | Parse templates once, keep a `VarScope` stack, `resolve(&RequestSpec, &VarScope) -> Result<ResolvedRequest, ResolveError>`. |
| `http` | `Runner` wraps one shared `reqwest::Client`. `async fn send(&self, ResolvedRequest) -> Result<Response, HttpError>`. Handles timeouts and a body size cap. Cancellation works by dropping or aborting the task. |
| `capture` | Apply `capture` rules to a `Response` and return `Vec<(String, Value)>`. |
| `error` | `thiserror` enums: `StoreError`, `ResolveError`, `HttpError`, `CaptureError`. |

**Response model**

```rust
pub struct Response {
    pub status: u16,
    pub reason: Option<String>,
    pub headers: Vec<(String, String)>,   // keeps order and duplicates
    pub body: Bytes,                      // raw bytes, capped (default 10 MiB)
    pub truncated: bool,
    pub content_type: Option<String>,
    pub elapsed: Duration,
    pub size: u64,
    pub resolved: ResolvedRequest,        // the request that was actually sent
}
```

Core is async, but it never spawns tasks itself and never owns UI state. Callers
(TUI, CLI, MCP) decide concurrency.

### 8. TUI architecture (Elm-style)

**Principle:** the UI loop exclusively owns `AppState`. Nothing else mutates it.
There is no `Arc<Mutex<AppState>>`.

```rust
enum Event {
    Key(KeyEvent), Resize(u16, u16), Tick,
    HttpFinished { run: RunId, result: Result<Response, HttpError> },
    // later:
    LlmDelta { turn: TurnId, text: String },
    LlmToolCall { turn: TurnId, call: ToolCall },
    LlmFinished { turn: TurnId, result: Result<(), LlmError> },
}

enum Effect {
    SendHttp { run: RunId, req: ResolvedRequest },
    Cancel(RunId),
    SaveRequest(RequestSpec), SaveEnv(..),
    OpenEditor(PathBuf),            // suspend TUI, run $EDITOR, reload
    Quit,
    // later: StartLlmTurn {..}
}

fn update(state: &mut AppState, ev: Event) -> Vec<Effect>;   // pure: no I/O
fn view(state: &AppState, frame: &mut Frame);               // pure: rendering only
```

**Loop**

```mermaid
sequenceDiagram
    participant In as crossterm EventStream task
    participant Tx as mpsc<Event>
    participant L as UI loop (owns AppState)
    participant FX as Effect runner
    participant H as HTTP task (core::Runner)
    In->>Tx: Event::Key
    Tx->>L: recv (drain batch)
    L->>L: effects = update(&mut state, ev)
    L->>FX: run(effects)
    FX->>H: tokio::spawn(runner.send(req))
    L->>L: terminal.draw(view) if dirty
    H->>Tx: Event::HttpFinished{run, result}
    Tx->>L: recv → update → draw
```

- `update` performs no I/O, which makes it unit-testable. Effects are executed by a
  small runner that holds the `Sender<Event>`, the core `Runner`, and a
  `HashMap<RunId, AbortHandle>` for cancellation. That map is loop-local, not
  shared state.
- **Stale results:** each send gets a fresh `RunId`. A `HttpFinished` whose id is
  no longer the active run is ignored (or just recorded in history).
- **Rendering:** the loop drains every queued event, then draws once if the state is
  dirty. A 250 ms `Tick` drives the spinner and elapsed timer only while work is in
  flight.
- **Terminal safety:** a panic hook and a drop guard restore the terminal (raw mode
  and alternate screen) on any exit path.

### 9. Screen layout (from the sketch)

```
┌ project: todopad ▾   env: dev ▾   [Variables]   [ AI: e.g. call todos ...... ] ┐
├──────────────┬──────────────────────────────────────────────────────────────────┤
│ APIs         │ GET  https://{{server}}/api/todos          [headers]  [Go]        │
│ ▶ get_todos  ├──────────────────────────────────────────────────────┬───────────┤
│   create_todo│ {                                                     │ Response ◀│
│   delete_todo│   "items": [ ... ]                                    │ Request   │
│   auth       │ }                                                     │           │
│              │                                                       │           │
│ [Add] [Edit] │                                                       │           │
├──────────────┴──────────────────────────────────────────────────────┴───────────┤
│ 200 OK · 42 ms · 1.2 KB      ? help  Tab focus  ^R send  / AI  q quit           │  ← proposed status bar
└──────────────────────────────────────────────────────────────────────────────────┘
```

| Region | Behaviour |
|---|---|
| Top bar | Project and env pickers open a popup list. `Variables` opens a modal table showing the effective value and source layer of each var. The AI input is a single-line `ratatui-textarea`. |
| Sidebar | Request list. `Enter` selects. `a` adds, `e` edits. Shows a method badge and a spinner while running. |
| Request line | Method selector plus URL (`ratatui-textarea`). Unresolved `{{vars}}` are highlighted. `headers` opens a modal key/value editor. `Go` = `Ctrl+R` (also `Ctrl+Enter` where the terminal can report it). |
| Main pane | The right-hand tabs switch between **Response** (status, pretty JSON, scrollable, with headers sub-view) and **Request** (body editor). |
| Status bar | Proposed addition: last status, timing, size, errors, key hints. |

Focus moves with `Tab` / `Shift+Tab` across top bar → sidebar → request line → main
pane. Global keys work everywhere unless a text field captures them.

### 10. AI chat (phase 2, design outline)

- **Provider abstraction** in a new crate `duta-agent`. A `trait LlmProvider` exposes
  a streaming `chat(messages, tools) -> Stream<LlmEvent>`. The first implementation
  targets one provider (see open questions).
- **Tools exposed to the model.** The same definitions are later reused by the MCP
  server:
  - `list_requests()` returns names, methods, URLs and descriptions.
  - `get_request(name)` returns the spec, with secrets masked.
  - `run_request(name, overrides?)` returns a summarised response (status, headers,
    truncated body).
  - `set_variable(name, value)` / `get_variables()` read and write runtime vars,
    with secrets masked.
- **Chaining.** The model calls `run_request("auth")`. Captures fill `token`. The
  model then calls `run_request("get_todos")`. Everything is visible in the UI.
- **Flow.** The LLM stream task sends `LlmDelta` / `LlmToolCall` events. `update`
  turns a tool call into an `Effect::SendHttp` (through a confirmation step if
  required). The result goes back to the model as a tool result. The agent loop
  state lives in `AppState`, never inside the task.
- **Safety.** Non-GET requests and the `prod` env require user confirmation. Secrets
  are never sent to the LLM, and response bodies are truncated before they are sent.

### 11. Error handling and logging

- **Core:** typed errors with `thiserror`, carrying context (file path, request
  name, missing var names).
- **TUI:** `anyhow` at the edges. User-facing errors go to the status bar and a
  dismissible popup. The app does not crash on bad YAML: the request is shown
  as invalid along with its error.
- **Logging:** `tracing` writes to a file (`$XDG_STATE_HOME/duta/duta.log`), never
  to stdout, because stdout is the TUI.

### 12. Testing strategy

| Layer | Approach |
|---|---|
| core `vars` / `capture` / `store` | Table-driven unit tests and fixture projects under `examples/`. |
| core `http` | Integration tests against a local mock server (`wiremock` dev-dep). |
| TUI `update` | Pure-function tests: feed events, assert state and emitted effects. |
| TUI `view` | `ratatui::backend::TestBackend` with snapshot tests (`insta`). |
| CI | GitHub Actions: fmt, clippy `-D warnings`, test on Linux, macOS and Windows. |

### 13. Roadmap

| Milestone | Scope |
|---|---|
| **M0** Skeleton | Workspace, crates, terminal setup and teardown, empty layout, quit. |
| **M1** Browse | Load workspace, project and env pickers, sidebar, view request. |
| **M2** Send | Resolve vars, send via core runner, response view, cancel, status bar. |
| **M3** Edit | URL, method, headers and body editing. Save to YAML. Add, rename and delete requests. |
| **M4** Variables & chaining | Variables modal, captures, runtime vars, missing-var UX. |
| **M5** AI chat | `duta-agent`, provider, tools, streaming, confirmations. |
| **M6** CLI | `duta run <project> <request> --env dev`, for CI usage. |
| **M7** MCP | Expose the tools over MCP for external agents. |

### 14. Decisions

These questions were open in Draft v0.1. The proposed defaults were accepted.

| # | Topic | Decision |
|---|---|---|
| 1 | Workspace location | `--dir`, then `./.duta/`, then `<config_dir>/duta/`. |
| 2 | File granularity | One YAML file per request. |
| 3 | Response / Request views | *Revised:* no tab column. `r` switches between the request and response views and never runs; `Ctrl+R` runs and shows the response. Selecting a request shows its last response if it has one. |
| 4 | `headers` button | One modal with Headers and Query tabs. Auth is a header plus variables. |
| 5 | Add / Edit | In-TUI editing for URL, method, headers and body. `$EDITOR` for the rest. |
| 6 | Secrets | `envs/<env>.secret.yaml` (gitignored) plus `DUTA_<NAME>` process env vars. Keychain later. |
| 7 | AI transcript | An `AI` tab beside Response and Request. |
| 8 | LLM provider | Anthropic first, behind a trait. API key from an env var. |
| 9 | AI safety | Confirm non-GET requests and anything in an env named `prod`. |
| 10 | Response history | In memory only, the last 10 per request. |
| 11 | Body types | JSON, raw text and form-urlencoded. Multipart later. |
| 12 | Import | Post-v1. |
| 13 | License / MSRV | MIT OR Apache-2.0. Edition 2024, `rust-version = "1.89"`. |
| 14 | Text widget | `ratatui-textarea` replaces `tui-textarea`, which is pinned to ratatui 0.29. |

---


## Part 2 — Implementation Details

### 15. Repository layout

```
duta/
├── Cargo.toml                   # virtual workspace manifest (§16)
├── LICENSE-MIT, LICENSE-APACHE, README.md
├── .github/workflows/ci.yml
├── crates/
│   ├── duta-core/
│   │   ├── Cargo.toml
│   │   ├── src/
│   │   │   ├── lib.rs           # pub mod …; re-exports of the main types
│   │   │   ├── error.rs         # StoreError, ResolveError, HttpError, CaptureError
│   │   │   ├── model/
│   │   │   │   ├── mod.rs
│   │   │   │   ├── project.rs   # Workspace, ProjectRef, Project, ProjectManifest
│   │   │   │   ├── env.rs       # EnvFile, SecretFile, Environment
│   │   │   │   ├── request.rs   # RequestSpec, Method, Body, RequestSlot
│   │   │   │   └── response.rs  # Response, RunId
│   │   │   ├── store/
│   │   │   │   ├── mod.rs
│   │   │   │   ├── discover.rs  # workspace discovery
│   │   │   │   ├── load.rs      # load_project + validation
│   │   │   │   └── save.rs      # atomic writes, create/rename/delete
│   │   │   ├── vars/
│   │   │   │   ├── mod.rs
│   │   │   │   ├── template.rs  # Template parser ({{…}})
│   │   │   │   ├── scope.rs     # VarScope, Layer, EffectiveVar
│   │   │   │   ├── builtins.rs  # $uuid, $timestamp, $now_iso, $env.X
│   │   │   │   └── resolve.rs   # resolve(), unresolved(), ResolvedRequest
│   │   │   ├── http.rs          # Runner, RunnerConfig
│   │   │   └── capture.rs       # capture rules → runtime values
│   │   └── tests/               # integration tests (wiremock, fixture projects)
│   └── duta-tui/
│       ├── Cargo.toml           # [[bin]] name = "duta"
│       ├── src/
│       │   ├── main.rs          # clap args, logging, tokio main
│       │   ├── terminal.rs      # init / restore / suspend for $EDITOR
│       │   ├── app.rs           # the event loop (§20)
│       │   ├── event.rs         # Event enum, input forwarder, ticker
│       │   ├── effect.rs        # Effect enum, EffectRunner
│       │   ├── action.rs        # Action enum (semantic intents)
│       │   ├── keymap.rs        # (state, KeyEvent) → Option<Action>
│       │   ├── state/
│       │   │   ├── mod.rs       # AppState
│       │   │   ├── draft.rs     # Draft (editable request)
│       │   │   ├── runs.rs      # RunState, RunRecord
│       │   │   ├── response_view.rs
│       │   │   └── modal.rs     # Modal and its sub-states
│       │   ├── update/
│       │   │   ├── mod.rs       # update(): Event → apply(Action) / handlers
│       │   │   ├── send.rs      # send / cancel / http result handling
│       │   │   ├── edit.rs      # drafts, save, new/rename/delete
│       │   │   └── modal.rs     # modal key handling
│       │   └── view/
│       │       ├── mod.rs       # view(): layout + dispatch
│       │       ├── theme.rs
│       │       ├── top_bar.rs, sidebar.rs, request_line.rs
│       │       ├── main_pane.rs, status_bar.rs
│       │       └── modal.rs
│       └── tests/               # update() tests, TestBackend snapshots
└── examples/todopad/            # sample project (§26)
```

### 16. Cargo manifests

**Root `Cargo.toml`**

```toml
[workspace]
resolver = "3"
members = ["crates/duta-core", "crates/duta-tui"]

[workspace.package]
version = "0.1.0"
edition = "2024"
rust-version = "1.89"
license = "MIT OR Apache-2.0"
repository = "https://github.com/madhanganesh/duta"

[workspace.dependencies]
duta-core          = { path = "crates/duta-core", version = "0.1.0" }
tokio              = { version = "1.54", default-features = false }
reqwest            = { version = "0.13", default-features = false, features = ["rustls", "http2", "charset", "system-proxy", "json", "form", "gzip", "brotli", "deflate"] }
serde              = { version = "1", features = ["derive"] }
serde_json         = { version = "1", features = ["preserve_order"] }
serde_yaml         = "0.9"
serde_json_path    = "0.7"
thiserror          = "2"
anyhow             = "1"
indexmap           = { version = "2", features = ["serde"] }
bytes              = "1"
uuid               = { version = "1", features = ["v4"] }
jiff               = "0.2"
dirs               = "7"
ratatui            = "0.30"
crossterm          = { version = "0.29", features = ["event-stream"] }
ratatui-textarea   = "0.9"
futures            = "0.3"
clap               = { version = "4", features = ["derive"] }
tracing            = "0.1"
tracing-subscriber = { version = "0.3", features = ["env-filter"] }
tracing-appender   = "0.2"
# dev
wiremock           = "0.6"
insta              = "1"
tempfile           = "3"

[profile.release]
lto = "thin"
strip = true
```

- `crossterm` must be the same version that `ratatui` 0.30 uses (0.29), so cargo
  unifies them. Code imports crossterm types through `ratatui::crossterm` to avoid
  version skew. The direct dependency exists only to enable `event-stream`.
- `serde_json/preserve_order` keeps JSON keys in their original order when bodies are
  pretty-printed and round-tripped.
- `duta-core` uses `tokio` with only `time` (and `macros` and `rt` for tests).
  `duta-tui` uses `rt-multi-thread`, `macros`, `sync` and `time`.
- Pin exact versions at M0 with `cargo add`. The versions above were checked on
  2026-11-27.

### 17. duta-core: model

```rust
// model/request.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method { Get, Post, Put, Patch, Delete, Head, Options }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Body {
    Json(serde_json::Value),
    Text(String),
    Form(IndexMap<String, String>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,             // optional; the file stem is authoritative
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub method: Method,
    pub url: String,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub query: IndexMap<String, String>,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub headers: IndexMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Body>,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub capture: IndexMap<String, String>, // var name → capture expression (§19)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

/// One sidebar entry. A broken file is shown with ⚠ rather than aborting the load.
#[derive(Debug, Clone)]
pub enum RequestSlot {
    Ok    { name: String, file: PathBuf, spec: Box<RequestSpec> },
    Invalid { name: String, file: PathBuf, error: String },
}
```

```rust
// model/project.rs
pub struct Workspace { pub root: PathBuf, pub projects: Vec<ProjectRef> }
pub struct ProjectRef { pub name: String, pub dir: PathBuf }

#[derive(Serialize, Deserialize)] #[serde(deny_unknown_fields)]
pub struct ProjectManifest {
    #[serde(default)] pub name: Option<String>,   // display name; defaults to the dir name
    #[serde(default)] pub default_env: Option<String>,
    #[serde(default)] pub variables: IndexMap<String, VarValue>,
    #[serde(default)] pub order: Vec<String>,
}

pub struct Project {
    pub dir: PathBuf,
    pub manifest: ProjectManifest,
    pub envs: IndexMap<String, Environment>,   // sorted by name
    pub requests: Vec<RequestSlot>,            // `order` first, then alphabetical
    pub warnings: Vec<String>,                 // non-fatal load problems
}

// model/env.rs
pub struct Environment {
    pub name: String,
    pub file: PathBuf,
    pub variables: IndexMap<String, VarValue>,
    pub secret_names: Vec<String>,
    pub secret_values: IndexMap<String, VarValue>,  // from <env>.secret.yaml, if present
}
```

`VarValue` is a newtype over `String` with a custom `Deserialize`. It accepts any YAML
scalar (`8080`, `true`, `"x"`) and stores its string form. Sequences and maps are
rejected with a clear error.

```rust
// model/response.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RunId(pub u64);

#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    pub reason: Option<String>,
    pub http_version: String,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
    pub truncated: bool,
    pub size: u64,              // Content-Length if known, else bytes read
    pub content_type: Option<String>,
    pub elapsed: Duration,      // from send to last body byte
    pub resolved: ResolvedRequest,
}
impl Response {
    pub fn is_success(&self) -> bool;          // 2xx
    pub fn json(&self) -> Option<serde_json::Value>;   // parse the body if possible
    pub fn header(&self, name: &str) -> Option<&str>;  // case-insensitive
}
```

### 18. duta-core: store

```rust
pub fn discover(dir: Option<&Path>) -> Result<Workspace, StoreError>;
pub fn load_project(dir: &Path) -> Result<Project, StoreError>;
pub fn create_project(root: &Path, name: &str) -> Result<ProjectRef, StoreError>;
pub fn create_env(project_dir: &Path, name: &str) -> Result<PathBuf, StoreError>;
pub fn save_request(project_dir: &Path, name: &str, spec: &RequestSpec) -> Result<PathBuf, StoreError>;
pub fn rename_request(project_dir: &Path, from: &str, to: &str) -> Result<PathBuf, StoreError>;
pub fn delete_request(project_dir: &Path, name: &str) -> Result<(), StoreError>;
pub fn validate_name(name: &str) -> Result<(), StoreError>;   // ^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$
```

**Discovery.** The workspace root is chosen as follows:

1. `--dir <path>` if given.
2. Otherwise `./.duta/` if it exists.
3. Otherwise the global workspace, created if missing: `$XDG_CONFIG_HOME/duta` or
   `~/.config/duta` on Unix (macOS included, since these are hand-edited files), and
   `%APPDATA%\duta` on Windows.

A project's identity is its directory name. `name:` in `duta.yaml` is an optional
display name.

If the root itself contains a `duta.yaml`, the workspace has a single project.
Otherwise every direct subdirectory containing a `duta.yaml` is a project. An empty
workspace shows an empty-state screen ("press `n` or `Ctrl+N` to create a project").

**Loading rules**

- An unreadable directory or an invalid `duta.yaml` is a fatal error for that project
  (`StoreError::Manifest { path, source }`).
- Each `requests/*.yaml` becomes a `RequestSlot`. A parse or validation error turns it
  into `Invalid` and does not block the others.
- Each `envs/*.yaml`, excluding `*.secret.yaml`, becomes an env. A matching
  `<env>.secret.yaml` is merged in when present.
- Validation covers:
  - the file stem satisfies `validate_name`;
  - `name`, if present, equals the stem (otherwise a warning);
  - every capture expression compiles (§19);
  - every `{{…}}` template parses (§19).

  Validation does **not** require variables to exist, since they may come from
  runtime values.

**Saving**

- Writes go to `.<file>.tmp` in the same directory, followed by `fs::rename`, so a
  save is atomic.
- `serde_yaml` does not preserve comments or formatting. duta writes a file only
  when the user explicitly saves an edited request. This limitation goes in the
  README.
- `create_project` writes `duta.yaml`, `envs/dev.yaml`, an empty `requests/`
  directory, and a `.gitignore` containing `envs/*.secret.yaml`.

### 19. duta-core: variables, resolution and capture

**Template grammar**

```
template := (literal | "\{{" | var)*
var      := "{{" ws? ref (":json")? ws? "}}"
ref      := ident                 # user variable
          | "$env." ident         # process environment variable
          | "$uuid" | "$timestamp" | "$now_iso"
ident    := [A-Za-z_][A-Za-z0-9_.-]*
```

An unclosed `{{` is a parse error with a character offset.

```rust
pub struct Template { segments: Vec<Segment> }
enum Segment { Lit(String), Var { r: VarRef, json: bool } }
pub enum VarRef { User(String), ProcessEnv(String), Builtin(Builtin) }

impl Template {
    pub fn parse(s: &str) -> Result<Template, TemplateError>;
    pub fn vars(&self) -> impl Iterator<Item = &VarRef>;
}
```

**Scope**

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer { Runtime, Secret, Env, Project, Process, Builtin }

pub type RuntimeVars = IndexMap<String, serde_json::Value>;   // values may be non-strings

pub struct VarScope { /* owned snapshot of the layers */ }
impl VarScope {
    pub fn build(project: &Project, env: Option<&Environment>, runtime: &RuntimeVars) -> Self;
    pub fn lookup(&self, name: &str) -> Option<(&serde_json::Value, Layer)>;
    pub fn is_secret(&self, name: &str) -> bool;
    pub fn effective(&self) -> Vec<EffectiveVar>;   // used by the Variables modal
}
pub struct EffectiveVar { pub name: String, pub display: String, pub layer: Layer, pub secret: bool, pub missing: bool }
```

- Precedence is Runtime > Secret > Env > Project.
- A secret's value comes from the process env var `DUTA_<UPPER_SNAKE(name)>` first,
  then from `<env>.secret.yaml`. Names listed in `secrets:` that have no value
  appear as `missing`.
- `{{$env.X}}` reads `std::env::var("X")` at resolve time.

**Resolution**

```rust
pub struct ResolvedRequest {
    pub name: String,
    pub method: Method,
    pub url: reqwest::Url,                  // query params already appended
    pub headers: Vec<(String, String)>,
    pub body: ResolvedBody,
    pub timeout: Option<Duration>,
    pub(crate) secret_values: Vec<String>,  // for redaction
}
pub enum ResolvedBody { None, Json(serde_json::Value), Text(String), Form(Vec<(String, String)>) }

pub fn resolve(name: &str, spec: &RequestSpec, scope: &VarScope) -> Result<ResolvedRequest, ResolveError>;
pub fn unresolved(spec: &RequestSpec, scope: &VarScope) -> Vec<String>;   // for UI hints
impl ResolvedRequest { pub fn redacted(&self) -> ResolvedRequest; }        // secrets → "••••"
```

- **Expansion.** Rendering a user variable looks it up, then renders its value as a
  template. A visited-stack catches cycles (`ResolveError::Cycle(vec!["a","b","a"])`).
  The depth limit is 8.
- **Missing variables.** All missing names are collected in one pass and returned as
  a single `ResolveError::Missing(Vec<String>)` (sorted and de-duplicated).
- **Value to string.** A string value is inserted raw. Any other JSON value is
  inserted in its compact JSON form.
- **JSON bodies.** The resolver walks the `Value`. Each string leaf is rendered. If a
  leaf is exactly `"{{x:json}}"`, the leaf is replaced by the parsed JSON value of
  `x` (`ResolveError::NotJson(x)` if parsing fails). Object keys are rendered as
  plain strings.
- **URL.** The resolver renders the URL and prepends `http://` when it contains no
  `://`. It then parses the result with `Url::parse` (`ResolveError::InvalidUrl`)
  and appends each rendered `query` pair via `query_pairs_mut()`.
- **Headers.** Names and values are rendered. An invalid header name or value is an
  `InvalidHeader` error. If the body is JSON and no `Content-Type` is set, the runner
  adds `application/json`.

**Capture**

```rust
pub enum CaptureExpr { JsonPath(serde_json_path::JsonPath), Header(String), Status }
pub fn parse_capture(expr: &str) -> Result<CaptureExpr, CaptureError>;
pub struct CaptureOutcome { pub values: Vec<(String, serde_json::Value)>, pub errors: Vec<CaptureError> }
pub fn apply(rules: &IndexMap<String, String>, resp: &Response) -> CaptureOutcome;
```

- **Expression syntax.** An expression starting with `$` is JSONPath (RFC 9535).
  `header:<Name>` reads a response header. `status` reads the status code.
- **When captures run.** Captures are applied **only for 2xx responses**, so a 401
  body never overwrites `token`. For other statuses the outcome is empty and the
  status bar says "captures skipped (401)".
- **JSONPath matching.** A path must match exactly one node: zero matches is
  `NoMatch` and several is `Ambiguous(n)`. A body that isn't JSON is `NotJson`.
  Each error is reported individually, and successful captures still apply.

### 20. duta-core: HTTP runner

```rust
pub struct RunnerConfig {
    pub default_timeout: Duration,   // 30 s
    pub connect_timeout: Duration,   // 10 s
    pub max_body_bytes: usize,       // 10 MiB
    pub max_redirects: usize,        // 10
    pub user_agent: String,          // "duta/<version>"
}
pub struct Runner { client: reqwest::Client, cfg: RunnerConfig }
impl Runner {
    pub fn new(cfg: RunnerConfig) -> Result<Self, HttpError>;
    pub async fn send(&self, req: ResolvedRequest) -> Result<Response, HttpError>;
}
```

- A single `reqwest::Client` is shared. It is cheap to clone, so `Runner` is
  `Clone` too. A per-request `timeout` overrides the default.
- **Body reading.** The body is read in a `while let Some(chunk) = resp.chunk().await?`
  loop. Reading stops once `max_body_bytes` is reached and sets `truncated = true`.
- **Cancellation.** The caller drops or aborts the future. reqwest then closes the
  connection. Nothing extra is needed in core.
- **Errors.** Errors map to a `Clone`-able `HttpError` so that reqwest types stay out
  of the public API:

  ```rust
  #[derive(Debug, Clone, thiserror::Error)]
  pub enum HttpError {
      #[error("request timed out after {0:?}")] Timeout(Duration),
      #[error("could not connect: {0}")]         Connect(String),
      #[error("redirect error: {0}")]            Redirect(String),
      #[error("error reading body: {0}")]        Body(String),
      #[error("request failed: {0}")]            Other(String),
      #[error("http client setup failed: {0}")]  Builder(String),
  }
  ```

  The mapping uses `e.is_timeout()`, `e.is_connect()`, `e.is_redirect()` and
  `e.is_body()`. The message is `e.to_string()` plus its `source()` chain, which
  makes TLS errors readable.

### 21. duta-tui: events, effects and actions

```rust
// event.rs
pub enum Event {
    Term(crossterm::event::Event),         // Key, Paste, Resize (mouse ignored for now)
    Tick,
    ProjectLoaded { dir: PathBuf, result: Result<Project, StoreError> },
    Http { run: RunId, request: String, result: Result<Response, HttpError> },
    Saved { request: String, result: Result<PathBuf, StoreError> },
    Deleted { request: String, result: Result<(), StoreError> },
    ProjectCreated(Result<ProjectRef, StoreError>),
    EditorClosed { path: PathBuf, result: Result<(), String> },
    // M5: Llm { turn: TurnId, ev: LlmEvent },
}

// effect.rs
pub enum Effect {
    LoadProject(PathBuf),
    SendHttp { run: RunId, request: String, req: ResolvedRequest },
    Cancel(RunId),
    SaveRequest { dir: PathBuf, name: String, spec: RequestSpec, rename_from: Option<String> },
    DeleteRequest { dir: PathBuf, name: String },
    CreateProject { root: PathBuf, name: String },
    CreateEnv { dir: PathBuf, name: String },
    OpenInEditor(PathBuf),
    Quit,
}

// action.rs: what a key means, independent of which key it is.
// The AI agent (M5) will drive the app via the same Actions.
pub enum Action {
    Quit, ForceQuit, Help,
    FocusNext, FocusPrev, Focus(Focus),
    Up, Down, PageUp, PageDown, Top, Bottom,
    Select,                       // Enter on a list item
    StartEdit, StopEdit,          // enter / leave a text field
    Send, Cancel, Save,
    OpenPicker(PickerKind),       // Project | Env | Method
    OpenVariables, OpenHeaders,
    NewRequest, RenameRequest, DeleteRequest, EditInEditor, NewProject, NewEnv,
    ShowTab(MainTab), ToggleResponseHeaders, CycleBodyKind,
    ModalConfirm, ModalCancel,
}
```

**EffectRunner** (owned by the loop, never shared):

```rust
pub struct EffectRunner {
    tx: mpsc::Sender<Event>,
    http: duta_core::http::Runner,
    inflight: HashMap<RunId, tokio::task::AbortHandle>,
}
pub enum Control { Continue, Quit, Editor(PathBuf) }

impl EffectRunner {
    pub fn run(&mut self, e: Effect) -> Control {
        match e {
            Effect::SendHttp { run, request, req } => {
                let (tx, http) = (self.tx.clone(), self.http.clone());
                let h = tokio::spawn(async move {
                    let result = http.send(req).await;
                    let _ = tx.send(Event::Http { run, request, result }).await;
                });
                self.inflight.insert(run, h.abort_handle());
            }
            Effect::Cancel(run) => if let Some(h) = self.inflight.remove(&run) { h.abort() },
            Effect::LoadProject(dir) => self.blocking(move || Event::ProjectLoaded { result: store::load_project(&dir), dir }),
            // SaveRequest / DeleteRequest / CreateProject: same pattern via spawn_blocking
            Effect::OpenInEditor(p) => return Control::Editor(p),
            Effect::Quit => return Control::Quit,
            ..
        }
        Control::Continue
    }
}
```

`inflight` entries are removed when the matching `Event::Http` arrives. The loop calls
`fx.finished(run)` before passing the event to `update`.

### 22. duta-tui: the event loop

```rust
pub async fn run(mut term: DefaultTerminal, mut state: AppState, initial: Vec<Effect>) -> anyhow::Result<()> {
    let (tx, mut rx) = mpsc::channel::<Event>(256);
    let mut fx = EffectRunner::new(tx.clone(), Runner::new(RunnerConfig::default())?);
    let mut input = spawn_input(tx.clone());     // crossterm EventStream → Event::Term
    let _ticker = spawn_ticker(tx.clone(), Duration::from_millis(250));

    for e in initial { fx.run(e); }
    term.draw(|f| view(&state, f))?;

    while let Some(ev) = rx.recv().await {
        let mut effects = handle(&mut fx, &mut state, ev);
        while let Ok(ev) = rx.try_recv() { effects.extend(handle(&mut fx, &mut state, ev)); }
        for e in effects {
            match fx.run(e) {
                Control::Continue => {}
                Control::Quit => return Ok(()),
                Control::Editor(path) => {
                    input.abort(); let _ = input.await;           // stop stealing stdin
                    let result = terminal::suspend_and_edit(&mut term, &path).await;
                    input = spawn_input(tx.clone());
                    let _ = tx.send(Event::EditorClosed { path, result }).await;
                }
            }
        }
        if std::mem::take(&mut state.dirty) { term.draw(|f| view(&state, f))?; }
    }
    Ok(())
}
```

- The input forwarder ignores `KeyEventKind::Release` and `Repeat`, because Windows
  reports both.
- On `Tick`, `update` sets `dirty` only while a run is in flight (spinner and elapsed
  counter), so an idle app does not redraw.
- **Terminal setup** (`terminal.rs`):
  - `ratatui::init()` enables raw mode, the alternate screen and a restoring panic
    hook.
  - Bracketed paste is enabled.
  - If `supports_keyboard_enhancement()` returns true, duta pushes
    `DISAMBIGUATE_ESCAPE_CODES` so that `Ctrl+Enter` can be detected.
  - `restore()` reverses all of this. `main` calls it on every exit path.
- **Editor.** `suspend_and_edit` restores the terminal, then runs `$VISUAL`, then
  `$EDITOR`, then `vi` (`notepad` on Windows) through `spawn_blocking`. The editor
  string is split on whitespace so that `code -w` works. Afterwards it re-inits the
  terminal and calls `term.clear()`. Handling `EditorClosed` emits
  `Effect::LoadProject` to pick up the changes.
- **Risk to verify in M3.** crossterm's reader thread can swallow the first keystroke
  meant for the editor. Aborting and awaiting the input task before launching the
  editor is the mitigation. A manual test is part of M3's acceptance criteria.

### 23. duta-tui: state

```rust
pub struct AppState {
    pub workspace: Workspace,
    pub project: Option<Project>,
    pub env: Option<String>,
    pub runtime: HashMap<String, RuntimeVars>,      // per env name; in memory only
    pub selected: usize,                            // index into project.requests
    pub drafts: HashMap<String, Draft>,             // per request name, created lazily
    pub runs: RunState,
    pub response_view: ResponseView,
    pub focus: Focus,
    pub editing: bool,                              // a text field has the keyboard
    pub main_tab: MainTab,                          // Response | Request  (Ai in M5)
    pub modal: Option<Modal>,
    pub status: Status,                             // { text, level: Info|Ok|Warn|Error, at }
    pub dirty: bool,
    next_run: u64,
}

pub enum Focus { Sidebar, Method, Url, Main /*, AiInput (M5) */ }

pub struct Draft {
    pub base: RequestSpec,                 // as loaded or last saved
    pub method: Method,
    pub url: TextArea<'static>,            // single line
    pub body_kind: BodyKind,               // None | Json | Text | Form
    pub body: TextArea<'static>,           // Json: pretty JSON; Form: `key=value` lines
    pub headers: IndexMap<String, String>,
    pub query: IndexMap<String, String>,
}
impl Draft {
    pub fn from_spec(spec: &RequestSpec) -> Self;
    pub fn to_spec(&self) -> Result<RequestSpec, DraftError>;   // parses the body text
    pub fn is_modified(&self) -> bool;                          // to_spec() != base
}

pub struct RunState {
    pub active: HashMap<String, (RunId, Instant)>,           // request → in-flight run
    pub history: HashMap<String, VecDeque<RunRecord>>,      // newest first, capacity 10
}
pub struct RunRecord {
    pub run: RunId,
    pub at: jiff::Timestamp,
    pub outcome: Result<Response, HttpError>,
    pub captured: Vec<(String, serde_json::Value)>,
    pub capture_errors: Vec<String>,
}

pub struct ResponseView {
    pub show_headers: bool,
    pub scroll: u16,
    pub cache: Option<(RunId, Vec<Line<'static>>)>,   // pretty and highlighted once per run
}

pub enum Modal {
    Picker(Picker),                       // project / env / method; type-to-filter, Ctrl+N creates
    Variables(VarsModal),                 // table; edit or remove runtime values
    Headers(KvModal),                     // Headers | Query tabs; add / edit / delete rows
    Input { purpose: InputPurpose, field: TextArea<'static>, error: Option<String> }, // new, rename, new project
    Confirm { message: String, on_yes: Action },
    Help { scroll: u16 },                 // two columns; j/k scroll
}
```

- **The draft is the source of truth for the editor.** Sending uses the draft as it
  stands, including unsaved changes, as Postman does. Saving writes
  `draft.to_spec()` and resets `base`.
- **JSON body errors.** If a JSON body fails to parse on send or save, the status bar
  shows `body: invalid JSON at line L col C` and no effect is emitted. A literal
  `"{{x:json}}"` is valid JSON, so typed variables still work.
- **Response cache.** The response cache is built in `update` when `Event::Http`
  arrives, which is the only CPU-heavy step. Bodies larger than 2 MiB are shown
  as raw text without pretty-printing or highlighting. Non-UTF-8 bodies show
  `<binary, N bytes>`.
- **Switching env or project.** The selection is kept by name where possible.
  Drafts are kept per project. Switching away from a project with unsaved drafts
  opens a `Confirm`.

### 24. duta-tui: update and key handling

```rust
pub fn update(s: &mut AppState, ev: Event) -> Vec<Effect> {
    s.dirty = true;   // every event except an idle Tick
    match ev {
        Event::Term(CtEvent::Key(k)) => match keymap::map(s, k) {
            Some(a) => apply(s, a),
            None => { input::forward(s, k); vec![] }   // to the focused TextArea, if editing
        },
        Event::Term(CtEvent::Paste(t)) => { input::paste(s, &t); vec![] }
        Event::Term(_) => vec![],
        Event::Tick => { s.dirty = !s.runs.active.is_empty(); vec![] }
        Event::Http { run, request, result } => send::on_result(s, run, request, result),
        Event::ProjectLoaded { dir, result } => on_project_loaded(s, dir, result),
        Event::Saved { .. } | Event::Deleted { .. } | Event::ProjectCreated(_) => edit::on_store_result(s, ev),
        Event::EditorClosed { result, .. } => edit::on_editor_closed(s, result),
    }
}
pub fn apply(s: &mut AppState, a: Action) -> Vec<Effect>;
```

**Send flow** (`update/send.rs`):

1. If no request is selected, or the slot is `Invalid`, show an error and stop.
2. Call `draft.to_spec()`. On error, show it in the status bar.
3. Build `VarScope::build(project, env, runtime[env])` and call `resolve`.
4. On `Missing(names)`: the status bar shows `missing: token, title (v to set)`.
   Pressing `v` opens the Variables modal with those rows added and focused.
5. If `runs.active` already has a run for this request, emit `Effect::Cancel(old)`.
6. Allocate a `RunId`, insert it into `runs.active`, emit `Effect::SendHttp`, and
   switch `main_tab` to Response.
7. `on_result`: if `active[request]` doesn't match `run`, drop the event (it was
   cancelled or superseded). Otherwise remove it from `active`. If the response is
   OK, apply captures into `runtime[env]`. Push a `RunRecord`, rebuild the
   response cache, and set the status, e.g.
   `200 OK · 42 ms · 1.2 KB · captured token`.

**Key handling** (`keymap.rs`). Keys are checked in this order: modal → global →
editing → navigation. When a text field has focus (`editing = true`), printable keys
go to the field and only the global and `Esc` keys are intercepted.

| Key | Context | Action |
|---|---|---|
| `Ctrl+C` | global | Quit (Confirm if any drafts are modified) |
| `Ctrl+R`, `Ctrl+Enter`¹ | global | Run and show the response (also while typing in a field) |
| `r` | navigation | Switch between the request and response views; never runs |
| `Ctrl+S` | global | Save the selected request |
| `Ctrl+P` | global | Project picker |
| `Ctrl+E` | global | Env picker |
| `↑`/`↓`, `Ctrl+J`/`Ctrl+K` | picker | Move the selection |
| typing | picker | Filter the list |
| `Enter` | picker | Open the selected item. If the filter matches nothing, the only row is `+ Create "<filter>"` |
| `Ctrl+N` | picker | New project / env: opens the name input, pre-filled with the filter text |
| `Esc` | picker | Close the picker without switching |
| `Esc` | editing / modal | Leave the field / close the modal (the edit is kept) |
| `Tab` / `Shift+Tab` | navigation | Focus next / previous: Sidebar → Method → Url → Main |
| `j`/`k`, `↑`/`↓`, `PgUp`/`PgDn`, `g`/`G` | navigation | Move or scroll in the focused pane |
| `Enter` / `i` | navigation | Sidebar: focus the main pane (the selection already follows the cursor). Method: open picker. Url, Main/Request: start editing |
| `H` | navigation | Toggle the response headers view |
| `t` | Main/Request | Cycle body kind: none → json → text → form |
| `t` | Main/Response, full-screen | Table view of a JSON response (`←`/`→` scroll it sideways) |
| `/`, `n`/`N` | Main/Response, full-screen | Search the response (smart case); next / previous match |
| `y` / `z` | navigation | Copy the response body (TSV in table view) / response full-screen |
| `h` | navigation | Headers / Query modal |
| `v` | navigation | Variables modal |
| `a` / `e` / `d` | Sidebar | Add / edit (and rename) / delete (asks first) a request |
| `e` / `E` | Sidebar | Edit name, method and URL in a form / open the request YAML in `$EDITOR` |
| `x` | navigation | Cancel the in-flight run |
| `n` / `Ctrl+N` | empty workspace | New project |
| `/` | request list / response | Search the requests / search the response. (The AI chat input, M5, needs another key.) |
| `Enter` / `Esc` | AI input | Send the message / leave the input (the draft is kept) |
| `?` | navigation | Help modal (generated from this keymap table) |
| `q` | navigation | Quit |

¹ Only where the terminal supports the kitty keyboard protocol.

Why `/` has no `Ctrl` variant: `/` can't be a global key, because it must type a
literal `/` in URL and body fields. While editing, press `Esc` and then `/`. `Ctrl+K`
was considered and rejected, because `ratatui-textarea` uses it for "delete to end
of line".

`/` is context-dependent, as in vim or less. When the response pane has focus, or
is full-screen, `/` searches it. Everywhere else in navigation mode it is reserved
for the chat. This replaced an earlier plan to use `Ctrl+F` for search: users
expect `/` in a pager-like view.

**No `Cmd` shortcuts.** On macOS the terminal app owns `Cmd` (`Cmd+N` opens a new
window or tab, `Cmd+P` prints), so a TUI never sees those keys. Every duta
shortcut uses `Ctrl`, `Esc` or a plain key. In raw mode duta receives `Ctrl+P` and
`Ctrl+N` itself, so zsh's history bindings for those keys don't interfere while duta
runs.

**Pickers.** The project and env pickers are centred popups listing every project
(or env), with the current one marked `●`. The list is filtered as you type
(case-insensitive substring). Creating a project writes the skeleton described in
§18 (`duta.yaml`, `envs/dev.yaml`, `requests/`, `.gitignore`) and switches to it.
Creating an env writes an empty `envs/<name>.yaml`.

Every keymap entry is defined once in `keymap.rs`, together with its help text. The
Help modal and the status-bar hints are rendered from those entries, so they cannot
drift apart.

### 25. duta-tui: view

```rust
pub fn view(s: &AppState, f: &mut Frame) {
    let area = f.area();
    if area.width < 60 || area.height < 15 { return too_small(f, area); }
    let [top, body, status] = Layout::vertical([Length(3), Min(0), Length(1)]).areas(area);
    let side_w = sidebar_width(s);            // clamp(longest name + 8, 18, 32)
    let [side, right] = Layout::horizontal([Length(side_w), Min(0)]).areas(body);
    let [req_line, main] = Layout::vertical([Length(3), Min(0)]).areas(right);
    let [content, tabs] = Layout::horizontal([Min(0), Length(14)]).areas(main);
    top_bar::render(s, f, top);
    sidebar::render(s, f, side);
    request_line::render(s, f, req_line);
    main_pane::render(s, f, content, tabs);
    status_bar::render(s, f, status);
    if let Some(m) = &s.modal { modal::render(s, m, f, centered(area, 70, 70)); }
}
```

- **Theme.** `Theme` holds every `Style`. Method badge colours are GET green, POST
  yellow, PUT blue, PATCH magenta and DELETE red. Status colours are 2xx green, 3xx
  cyan, 4xx yellow and 5xx red. When `NO_COLOR` is set, only bold and reverse are
  used.
- **Focus.** The focused pane gets a highlighted border. While editing, the cursor
  is shown and the border title reads `-- EDIT --`.
- **URL line.** When it isn't being edited, it is rendered as `Span`s with `{{var}}`
  coloured green (resolves) or red (missing), using `vars::unresolved`. While
  editing, the `TextArea` is rendered instead. `ratatui-textarea` can't style
  arbitrary ranges, so this split is deliberate.
- **Sidebar rows.** Each row is `METHOD name`, plus `●` if the draft is modified,
  `⚠` if the slot is invalid, and a spinner frame if a run is in flight.
- **Response pane.** A header line shows `200 OK · HTTP/1.1 · 42 ms · 1.2 KB ·
  application/json`, followed by the cached lines with a `Scrollbar`. A `(truncated
  at 10 MiB)` notice appears when it applies.
- **JSON highlighting.** A small hand-written tokenizer over the pretty-printed text
  (strings, keys, numbers, literals, punctuation). It needs no extra crate.

### 26. CLI, logging, examples, CI

- **CLI.** `duta [--dir <PATH>] [--project <NAME>] [--env <NAME>]` plus
  `--version` and `--help`, defined with clap derive in `main.rs`. Unknown project or
  env names cause an error before the TUI starts.
- **Logging.** `tracing-appender` writes a daily-rolling file under
  `dirs::state_dir()` (falling back to `dirs::cache_dir()`), in `duta/`. The filter
  comes from `DUTA_LOG` (default `info`). Secrets are never logged, and request logs
  use `ResolvedRequest::redacted()`.
- **examples/todopad.** A sample project that runs against public echo services, so
  no local server is needed:
  - The `dev` env sets `server: jsonplaceholder.typicode.com`.
  - `get_todos`, `create_todo` and `delete_todo` call `/todos`.
  - `auth` POSTs `{"access_token": "demo-{{$uuid}}"}` to `https://httpbin.org/anything`
    and captures `token: $.json.access_token`, which demonstrates chaining.
  - Tests use a copy of this project with `server` pointed at wiremock.
- **CI.** `.github/workflows/ci.yml` runs on ubuntu, macos and windows with
  `Swatinem/rust-cache`. It runs `cargo fmt --check`,
  `cargo clippy --workspace --all-targets -- -D warnings` and
  `cargo test --workspace`. A separate job checks the MSRV with
  `cargo +1.89 check --workspace`.

### 27. Testing plan

| Area | Tests |
|---|---|
| `vars::template` | parse literals, escapes, `$env.X`, builtins, `:json`, unclosed `{{`, whitespace |
| `vars::resolve` | precedence table, recursion, cycle, depth limit, missing (collects all), JSON leaf typing, query appending, `http://` default, invalid header |
| `vars::scope` | `DUTA_*` secret override, secret masking in `effective()`, `redacted()` |
| `capture` | match one, none, many; header; status; non-JSON body; skipped on non-2xx |
| `store` | load the fixture project; invalid request becomes `Invalid` while the rest load; `order` sorting; secret merge; atomic save round-trip; rename/delete; name validation (uses `tempfile`) |
| `http` (wiremock) | GET with query and headers; POST json/text/form; timeout → `Timeout`; body cap → `truncated`; redirect; connection refused → `Connect` |
| `update` | navigation and focus; send emits `SendHttp`; missing vars emit no effect and set the status; stale result is dropped; resend cancels the previous run; captures update `runtime[env]`; save emits `SaveRequest`; quit with unsaved changes → Confirm |
| `view` (insta + `TestBackend` 100×30) | empty workspace, fixture loaded, response shown, modal open, too-small terminal |

### 28. Milestone task breakdown

Each milestone is merged when its "Done when" criteria pass and CI is green.

**M0: Skeleton** ✅ *done*

1. Convert the root to a virtual workspace, delete `src/`, scaffold both crates, and
   add the licenses, README stub and CI.
2. `terminal.rs` (init, restore, panic hook), `event.rs` (input forwarder, ticker),
   `effect.rs` (only `Quit`), `app.rs` loop.
3. Minimal `AppState`, `update` (`q` and `Ctrl+C` quit), and `view` with a static
   layout matching the sketch and placeholder text.
4. Logging setup and clap args.

*Done when:* `cargo run` shows the layout, it redraws on resize, quitting restores
the terminal, and a forced `panic!` also restores it.

**M1: Browse** ✅ *done*

Implementation notes:
- `Focus` has only `Sidebar` and `Main` until M3 adds `Method` and `Url`.
- Moving in the sidebar selects immediately.
- `vars::template` and `capture::parse_capture` landed early, because load
  validation needs them.

1. `model/*`, `VarValue`, `error.rs`.
2. `store::discover` and `store::load_project` with validation, plus store tests.
3. `examples/todopad`.
4. `Effect::LoadProject` and `Event::ProjectLoaded`. The project and env pickers
   (`Ctrl+P` / `Ctrl+E`, `Modal::Picker` with filter). Creating a project or env from
   the picker (`Ctrl+N`, or `Enter` on `+ Create "<filter>"`) via `store::create_project`
   and `store::create_env`.
5. Sidebar (selection, method badges, ⚠ for invalid slots). The request line and the
   Request tab render read-only.
6. Help modal and status bar hints generated from the keymap.

*Done when:* `duta --dir examples` lists todopad, switches envs, browses requests,
and shows a broken YAML file with ⚠ and its error. `Ctrl+P` → `Ctrl+N` → `shop` creates
and opens a new `shop` project.

**M2: Send** ✅ *done*

Implementation notes:
- Capture *application* (`capture::apply`, 2xx only, into `runtime[env]`) landed
  here rather than in M4, because the send flow (§24, step 7) needs it and the
  todopad requests depend on the `auth` token. Runtime values are in memory only and
  cleared when switching projects. The Variables modal is still M4.
- `DUTA_*` secret overrides and the `*.secret.yaml` merge are implemented in
  `VarScope` (also listed for M4). `VarScope::build_with_process_env` lets tests
  substitute the process environment.
- There is no `ResponseView.cache`. Each `RunRecord` stores its formatted
  `body_lines`, built once in `update` when the response arrives. The Response tab
  renders only the visible window of lines, so large bodies scroll cheaply.
- `Layer` has `Runtime`, `Secret`, `Env` and `Project`. Process variables and
  builtins are not lookup layers.
- `ResolveError` adds `TooDeep` and `Template { at, error }`. `CaptureError` adds
  `NoMatch`, `Ambiguous`, `NotJson` and `NoHeader`.
- `RunRecord` has no timestamp yet (no `jiff` in the TUI). `AppState` keeps
  `now` and `ticks`, which ticks update while a run is in flight, so that `view`
  stays pure. The tick rate is 100 ms.
- The sidebar shows a spinner while a request runs, then its last status code
  (or `✗`).
- `Send` is ignored while a modal is open.

1. `vars::template`, `scope`, `builtins`, `resolve` with full unit tests.
2. `http::Runner` with wiremock tests.
3. Send flow, cancel (`x`), resend-supersedes, spinner and elapsed time.
4. `ResponseView`: pretty printing, JSON highlighting, scrolling, headers toggle,
   truncated and binary notices.
5. `RunState` history (in memory, 10 per request) and the status line.

*Done when:* `get_todos` against jsonplaceholder shows highlighted JSON; a missing
var shows a clear message; a timeout and a refused connection show readable
errors; and `update` tests pass.

**Variables panel (pulled forward from M4)** ✅ *done*

- `v` (navigation) opens `Modal::Variables(VarsModal)`. It lists `VarScope::effective()`
  for the current env: name, value (secrets `••••`) and source layer.
- Variables the selected request needs but can't resolve are added as `missing`
  rows, listed first, and the first is selected. The missing-variable status says
  `(v to set)`.
- `Enter`/`e` sets the selected variable's value; `a` adds a new one (name, then
  `Tab`/`Enter` to the value).
- `Pending.status` carries the message to show after a reload ("Saved token to
  envs/dev.yaml") instead of "Reloaded …".
- Values set here are **saved to disk** with `store::set_env_var`: to
  `envs/<env>.yaml`, or to `envs/<env>.secret.yaml` (created on demand) for
  secrets. The edit is one line under `variables:`, so comments and order are kept.
  The result is parsed and checked. Shapes the line edit can't handle (a flow map
  with entries, multi-line values) fall back to rewriting the file from its parsed
  form. Saving drops any captured value of the same name, then reloads the project.
  The panel stays open and refreshes.
- `d` drops a captured value from memory, or removes an env or secret value from
  its file. Project defaults (`duta.yaml`) are left alone. Captured values remain
  session-only and show as `captured`.
- Secrets stay masked: editing one starts empty, and typed characters show as `•`.

**M3: Edit** — *mostly done*

Done so far (adding requests):
- `a` (request list) → `InputPurpose::NewRequest` → `Effect::CreateRequest` →
  `store::create_request` writes `GET https://{{server}}/` (or `GET https://` when
  no `server` variable exists) → reload with `Pending { edit_url: true }`, so the
  URL field opens on the new request.
- Drafts are plain `RequestSpec`s in `AppState::drafts`, created on the first edit.
  `spec_of(name)` (draft, else file) is what the request line, Request tab, sidebar
  and send flow use. A draft that differs from the file shows `●`.
- The URL field is a small `LineEdit` (no `ratatui-textarea` yet): typing, paste,
  `←`/`→`, `Home`/`End`, `Backspace`/`Del`, `Ctrl+A`, `Ctrl+U`. `i` starts it and
  `Enter`/`Esc` end it. `Ctrl+R` and `Ctrl+S` work while editing, and any other
  action ends the edit first. `Focus` stays `Sidebar`/`Main`: the field is modal.
- `m` opens `PickerKind::Method` (filter, no create row).
- `Ctrl+S` validates and emits `SaveRequest`; `store::save_request` writes a temp
  file and renames it. The file is regenerated from the spec, so **comments in it
  are lost**. `u` drops the draft.
- `e` suspends the TUI, runs `$VISUAL`/`$EDITOR`/`vi`, then reloads. The input task
  is aborted and awaited first; a pty test confirmed every keystroke reached the
  editor. `terminal::resume` builds a fresh `Terminal` instead of calling
  `Terminal::clear`, because `clear` reads the cursor position and fails when the
  terminal doesn't answer. `e` is refused while a draft is unsaved, and it works on
  invalid files (that's how they get fixed).
- Guards: quitting with unsaved drafts needs a second press, and switching projects
  is refused until drafts are saved or reverted. There is no `Confirm` modal yet.

**Copy and full-screen response.** A terminal's own mouse selection spans whole
screen rows, and a TUI can't confine it to one pane. Capturing the mouse would
disable native selection everywhere, so instead:
- `y` copies the displayed body (pretty JSON or text) via `clipboard::copy`. It
  pipes into `pbcopy` / `wl-copy` / `xclip` / `xsel` / `clip`; over SSH, or if
  none works, it writes an OSC 52 sequence. This runs on the loop thread, so it
  can't interleave with a draw.
- `z` (`AppState::zoom`, `Ctx::Zoom`) renders only the body and the status line:
  no borders, padding or other panes. Scrolling keys work there, and `z`/`Esc`/`q`
  go back.

**Search and table view.**
- `/` (response pane focused, or full-screen) opens a prompt in the status bar.
  Matching is incremental and smart-case (any upper-case letter makes it case
  sensitive). The view jumps to the first match at or below the top, scrolling only
  if it's off-screen. `AppState::size` (from startup and resize events) gives
  `pane_height()`. `Enter` keeps the search; `n`/`N` move with wrap-around, and
  `Esc` cancels the prompt, then clears the search, then leaves the pane. Matches
  are recomputed from `view::line_texts` on demand; the view highlights only the
  visible lines (current match yellow, others cyan). Changing request clears it.
- `t` toggles `table_view`, a preference that sticks across responses. Each
  `RunRecord` builds its `Table` (`view::table`) when the response arrives:
  - an array of objects becomes rows with the union of keys as columns, plus `#`;
  - an array of scalars becomes `#`/`value`;
  - an object holding an array of objects shows that array, with a caption;
  - any other object becomes `key`/`value`.
  Cells are capped at 40 characters. Nested values are shown as compact JSON. The
  table doesn't wrap: `←`/`→` scroll it by 8 columns. In table view, `y` copies
  TSV.

**Request tab (editable).** It replaces the planned Headers/Query `KvModal`:
editing happens in place, so the `h` key is no longer needed.
- `request_rows(spec)` lists the selectable rows:
  `Query` items + `+ add`, `Headers` items + `+ add`, `Body · kind`, then the
  body text (json/text) or form fields + `+ add`, then `Capture` items + `+ add`,
  then `Settings` (description, timeout).
  `req_cursor` indexes it. The tab doesn't wrap, so `view::request_row_lines` maps
  rows to lines and the cursor is kept on screen.
- Keys (`Ctx::RequestTab`, focus Main): `j`/`k`/`g`/`G`/PgUp/PgDn move, `Enter`/`e`
  edit, `a` adds to the current section, `d` deletes (on the body: removes it), and
  `t` cycles none → json → text → form → none. A cycle that drops content says so.
- Rows edit in place (`RowEdit`: two `LineEdit`s; `Tab` switches, `Enter` applies,
  and on a new row's name moves to the value; `Esc` cancels). Validation:
  - templates must parse;
  - header names must be tokens;
  - capture names must be identifiers, with a valid `parse_capture`;
  - no duplicate keys;
  - timeout must be a positive integer or empty.
  Renames keep the entry's position (`shift_insert`).
- `Enter` on the body opens `BodyEdit`, a `ratatui-textarea` filling the pane, with
  line numbers and 2-space tabs. `Esc` applies it. Invalid JSON keeps the editor
  open, shows `body: invalid JSON at line L, column C`, and a second `Esc` discards
  the edits. Empty JSON means no body.
- Send/save while editing: an open row is applied first; if it's invalid, nothing
  is sent. The body editor's text is applied first; if it's invalid JSON, nothing
  is sent or saved.

**Views instead of tabs.** The tab column is gone and the pane title says which
view is showing (`Request · r runs it`, `Response · r back to the request`).
- `Action::ToggleView` (`r`) switches views and never runs, so looking at a
  request while it is in flight can't send it again. Only `Ctrl+R` (`Send`) runs,
  and it switches to the response. The response view of a request that never ran
  says `Press Ctrl+R to run <name>`.
- `AppState::show_default_view` runs on every selection change. It picks the
  response if the request has a past or in-flight run, else the request view, so a
  POST or DELETE never has to be re-run just to see its result. A newly opened
  project and `i` (edit the URL) show the request view.
- `1`/`2` are gone. The pane title says which view is showing; `r` and `^R` are
  in the pane's key footer.

**Request form; no buttons.**
- `a` and `e` (request list) open `Modal::RequestForm`, with fields Name, Method
  and URL. `Tab`/`↑`/`↓` move between fields. On Method, `←`/`→` step through
  `Method::ALL` and a letter jumps to the next method starting with it (`p` cycles
  POST, PUT and PATCH).
- New requests are written straight away (`CreateRequest`).
- For an existing request, a method or URL change goes into its draft. A new name
  renames the file at once: `store::rename_request` moves the file and rewrites
  the manifest's `order:` entries with a whole-word, comment-keeping edit (falling
  back to a rewrite). Drafts, run history and in-flight runs move to the new name.
- `E` opens the file in `$EDITOR`; `e` does so for invalid files, which have no
  spec to fill the form with.
- The sketch's `[Variables]`, `[headers]`, `[Go]`, `[Add]` and `[Edit]` buttons
  are removed: every one of them is a key (`v`, the request view, `r`, `a`, `e`),
  and the request line and the request list get the space.

**Key hints per pane.**
- The focused pane lists its own keys in a footer inside its border, wrapped to at
  most three lines. The footers come from `keymap::pane_hints(state, Pane)`:
  - `Requests`: add, edit, url and method;
  - `Request`: edit, add, delete and body type;
  - `Response`: search, table, copy, zoom and headers, once there is a response;
  - all of them: `r` (to the other view) and `^R` run, plus `x` cancel while it
    runs, `n` next while a search is active, and `u` revert with unsaved changes.
  Each item looks its key up in `BINDINGS` by (context, action), so footers can't
  disagree with the real bindings.
- In plain navigation, the status bar shows only keys that work everywhere: `Tab`,
  `v`, `^S`, `^P`, `^E`, `?` and `q`, with up to two thirds of the width. While a
  popup or a field has the keyboard, it shows that context's keys, as before.

**Read-only URL line; list search; focus after running.**
- `m` and the method picker are gone: `e` (the request form) changes the method.
- `i` edits the URL in place, query string included (`edit::full_url`). The
  cursor starts at the end, for the "change the id, run again" loop: `i`, edit,
  `Ctrl+R`.
  - Each keystroke updates the draft. `edit::split_url` turns everything after
    the first `?` back into the query section, so the request view stays in sync.
  - `Ctrl+R` sends and ends the edit; `Ctrl+S` saves and keeps it; `Enter`/`Esc`
    finish.
  - The view doesn't switch, so the last response stays visible while you edit.
  - The request form's URL field uses the same full URL.
  - A query written inside a file's `url:` moves into `query:` the first time the
    URL is edited this way.
- `Ctrl+R` also moves focus to the main pane, so the response's keys work at once.
- `/` in the request list (`Ctx::ListFilter`) filters it as you type, by name,
  method or URL (case-insensitive, `AppState::visible_requests`). The selection
  follows the matches, and `↑`/`↓` move among them. `Enter` keeps the filter
  (shown in the title as `APIs · /query`, and `j`/`k`/`g`/`G` stay within it);
  `Esc` clears it.
- **This takes `/` from the AI chat in the request list.** `/` now searches in both
  panes (list and response), so M5 needs another key to focus the chat input.

**Postman import.** `duta_core::import`:
- `postman::convert` is pure (JSON in, model out, plus notes);
  `import_postman(root, name, sources)` reads the files and writes the project.
  It writes nothing on error: a half-written project is removed.
- **Sources.** Comma-separated files or folders. A folder's `*.json` files are
  classified as a collection (`info` + `item`) or an environment (`values`). The
  first collection is used; others are noted.
- **Requests.** Flattened as `folder_request` slugs, unique, in collection order
  (that becomes `order:`). `url` objects give the query (disabled entries
  skipped). Path variables `:id` become `{{id}}`, with their values as project
  defaults.
- **Auth.** bearer and API key (header or query) become headers or query entries,
  inherited from the folder or collection unless the request sets its own.
  Basic auth is base64-encoded when it has no variables; otherwise it is noted.
- **Bodies.**
  - raw JSON becomes `json` (it falls back to `text` with a note when it isn't
    valid JSON, e.g. unquoted `{{n}}`), and other raw bodies become `text`;
  - urlencoded and form-data text fields become `form` (file fields are noted);
  - GraphQL becomes JSON `{query, variables}`.
- **Dynamic variables.** `$guid`/`$randomUUID`, `$timestamp` and `$isoTimestamp`
  map to `$uuid`, `$timestamp` and `$now_iso`. Others become plain variables, with
  a note.
- **Scripts.** Test-script lines `pm.{environment,collectionVariables,globals,
  variables}.set("x", <pm.response.json() path or an alias of it>)` become
  `capture:` rules. Other script lines are counted in the notes.
- **Variables and environments.** Collection variables become manifest
  variables. Environments become `envs/<slug>.yaml`; `secret`-typed values go to
  `<env>.secret.yaml`; disabled values are skipped. With no environment, a `dev`
  env is created.
- **Notes** go to `import-notes.txt` and the status bar.
- **TUI.** The new-project form (`Modal::ProjectForm`, replacing the name prompt
  for projects) has Name and Import-from fields. With an import, the name may be
  empty (it comes from the collection). Pasted paths may be quoted, use `~/`, or
  have escaped spaces.
- **Status bar.** Errors and warnings now come first in the status bar; the key
  hints get only the space the message leaves.

**OpenAPI import.** `import::openapi` handles OpenAPI 3.x and Swagger 2.0.
`import::import_project` (renamed from `import_postman`) detects the format of each
file (JSON or YAML) and uses a Postman collection if there is one, else the first
spec. Both converters produce `import::Converted`, so the writer is shared.
- **Operations.** Each operation becomes a request, named from `operationId` (with
  camelCase split into words) or from `method path`, in path order.
  - Path-level and operation parameters are merged. Path parameters become
    `{{x}}`, with their examples as project defaults.
  - Required query and header parameters use their example, default or enum
    value, else a `{{name}}` placeholder. Optional ones are listed in the
    description. Cookie parameters are noted.
- **Bodies.** The example (`example` / first of `examples`), else a skeleton from
  the schema: local `$ref`s resolved, `allOf` merged, the first `oneOf`/`anyOf`,
  `readOnly` properties skipped, format-aware strings, depth-limited.
  JSON becomes `json`; urlencoded and multipart become `form` (binary fields
  noted); `text/*` becomes `text`. Swagger 2 `body` and `formData` parameters map
  the same way.
- **Security.** The operation's, else the spec's (`[]` means none), first scheme:
  - http bearer, oauth2 and openIdConnect → `Authorization: Bearer {{token}}`;
  - http basic → `Basic {{basic_credentials}}`, with a note;
  - apiKey → a header or query parameter `{{<scheme_slug>}}`.
  The variables are declared as secrets of every environment, so `v` lists them
  as missing until set.
- **Servers.** Each server becomes an environment (named from its description)
  with `baseUrl`; server variables use their defaults, and relative URLs get
  `http://localhost`. Swagger 2 uses `schemes`, `host` and `basePath`.

**Paste a cURL command.** `import::curl::parse`:
- **Splitting.** It splits the command like a shell would: single, double and
  `$'…'` quotes, `\` escapes and line continuations.
- **Options it reads:**
  - `-X`, `-H`, `-d` / `--data*` / `--data-urlencode`, `--json`, `-F`, `-u`;
  - `-A`, `-e`, `-b`, `-G`, `-I`, `-m`, `--url`;
  - `--flag=value` and attached short values (`-XPOST`).
  Harmless flags are ignored (`-sSL`, `--compressed`, `-o …`). Others (`-k`,
  `@file`, proxies) are noted.
- **Bodies.** JSON data becomes `json`. `k=v&…` data becomes `form` (curl's
  default content type). Anything else becomes `text`. `-G` moves the data into
  the query.
- **Headers.** The client's own transport headers are dropped (`Content-Length`,
  `Host`, `Accept-Encoding`, `Connection`), and so is a JSON / form
  `Content-Type`, which duta sets itself.
- **URL.** Query values are percent-decoded, so they aren't encoded twice.
- **In the form.** In the request form, a paste starting with `curl ` is parsed:
  - it fills in the method, the URL with its query, and (for a new request) a
    unique suggested name;
  - it keeps the headers, body and timeout in `RequestForm::curl` for saving;
  - in the edit form, they replace the draft's, and captures and the description
    are kept;
  - the form shows a summary and the notes.

**Delete a request.** `d` / `Del` in the request list opens
`Modal::ConfirmDelete` (`y`/`Enter` deletes, `n`/`Esc` keeps).
`store::delete_request` removes the file, which may be an invalid one, and is fine
if it's already gone. It also drops the name from `order:`, editing the `- name`
line or the `[a, b]` flow list in place, with a rewrite as the fallback. Afterwards:
- the request's draft and history are dropped;
- a run in flight is cancelled;
- the next visible request (or the previous one) is selected.

**Duplicate a request.** `c` in the request list opens the request form with
`copy_of` set:
- the name is `<name>_copy`, or `_copy_2`… if taken;
- the method and URL are filled in;
- on `Enter`, the new request starts from the source's effective spec (its draft,
  if it has unsaved changes), with the form's name, method and URL.

Files with errors are refused (use `E`). The copy is not added to `order:`, so it
lists after the ordered requests.

**`f` runs.** `f` (Nav and Zoom contexts) is the run key; the footers show
`f fetch`. Footers list `f fetch` first, then the pane's keys, `i url` and
`r req/res`, and `/ search` last. `Ctrl+R` / `Ctrl+Enter` stay global, unadvertised except in help, so a
request can be run from inside a text field (the URL field, a row, the body
editor), where `f` types an `f`. Messages say "f runs it".

**Single-key `s`, `p`, `n`.** Nav bindings `s` (save), `p` (projects) and `n`
(environments) join `f`. The status bar advertises them; the `Ctrl+` versions stay
global for text fields and popups. `e` stays "edit", so environments use `n`. In
the main pane `n` is bound to `SearchNext` (the Main context wins over Nav);
`apply` turns it into the environment picker when there is no search.

**URL field: Enter fetches.** In `Ctx::UrlEdit`, `Enter` is `Send` (apply the
edit, run, focus the response) and `Esc` is `StopEdit`. While `url_edit` is open,
the sidebar and the main pane draw as unfocused, so only the URL bar has the
focus border. In popups and fields, `keymap::hints` lists only the context's own
keys, not the global `Ctrl+` ones.

**Header suggestions.** `suggest::for_row` lists suggestions for a header row
being edited, up to six, prefix matches before substring matches, leaving out an
exact match:
- **Names:** about 40 common request headers, minus those the request already
  has, shown once at least one character is typed.
- **Values:** known values for `Content-Type`, `Accept`, `Authorization`,
  `Cache-Control`, `Accept-Encoding`, `Accept-Language`, `Connection`, `Prefer`
  and `X-Requested-With`, all of them while the value is empty.

In `RowEdit`, `pick` is the highlighted suggestion:
- `↓`/`↑` move it, and do nothing when there are no suggestions;
- `Tab` takes it (on a name, the first one when none is highlighted) and moves to
  the value;
- `Enter` takes a highlighted one;
- typing clears the highlight.

The list is drawn under the row in the request view.

Still to do: saving request files without losing comments, and a reload key.

1. `Draft`: TextAreas for URL and body, method picker, body kind cycling, `●`
   modified marker.
2. Headers and Query `KvModal`.
3. Save (atomic) with `Ctrl+S`; new, rename and delete with Input and Confirm modals.
4. `$EDITOR` suspend/resume and reload. Verify manually that no keystrokes are lost.
5. Quit and project-switch guards for unsaved drafts. Bracketed paste into fields.

*Done when:* a request can be created from scratch, edited, sent unsaved, saved, and
the YAML diff looks hand-written.

**M4: Variables and chaining**

1. `capture` module, applied on 2xx, merged into `runtime[env]`.
2. Variables modal: effective values, source layer, masking, editing and removing
   runtime values.
3. Red/green `{{var}}` highlighting in the URL line, and the missing-var → `v` flow.
4. `DUTA_*` secret env vars and `*.secret.yaml` merge.

*Done when:* running `auth` and then `get_todos` sends `Authorization: Bearer
demo-…` without manual steps, and secrets never appear unmasked in the UI or logs.

**M5–M7** each get their own spec section before work starts:

- **M5: AI chat.**
  - Add a `duta-agent` crate containing the `LlmProvider` trait, an Anthropic
    provider (streaming Messages API over reqwest and SSE), and tool definitions.
  - Add an `AI` main tab and `Focus::AiInput`. `/` (navigation mode) focuses the
    input. `Enter` sends, and `Esc` leaves the input with the draft kept.
  - LLM events flow through `Event::Llm`, and tool calls become `Action`s or effects,
    with Confirm for non-GET requests and `prod`.
  - The key comes from `ANTHROPIC_API_KEY`.
- **M6: `duta-cli`.** `duta-cli run <project> <request> [--env] [--var k=v]`, which
  prints the response and exits non-zero on non-2xx.
- **M7: `duta-mcp`.** An MCP server exposing the `duta-agent` tools over stdio.
