# duta

**duta** (दूत, Sanskrit for *messenger*) is a fast, keyboard-driven API client for
the terminal, in the spirit of Postman.

- Requests, environments and variables are plain YAML files you can read, diff
  and commit.
- Run a request, read the response with JSON highlighting, search or view it as
  a table, and chain values from one response into the next request.
- Import an existing Postman collection or an OpenAPI / Swagger spec in one step.

![duta showing a JSON response from jsonplaceholder](docs/images/response.png)

> **Status: v0.1.** Usable day to day. Tested on macOS; Linux and Windows should
> work but are not yet tested. See [Known gaps](#known-gaps) and the roadmap in
> [`docs/tech-spec.md`](docs/tech-spec.md).

## Install

Requires Rust 1.89 or newer.

```sh
cargo install --path crates/duta-tui     # installs the `duta` binary
duta --help
```

Or build without installing: `cargo build --release`, then run
`target/release/duta`.

## Quick start

```sh
duta --dir examples        # the sample "todopad" project
```

1. `auth` is selected. Press `f` to run (fetch) it. It logs in to a public echo
   service and captures a `token`.
2. Press `j` to select `get_todos`, and `f` again: it sends the captured token
   and shows the JSON response.
3. Press `/` to search the response, `t` for a table view, `y` to copy it.
4. Press `i` to edit the URL (`_limit=5` → `2`), then `Enter` to fetch it again.

Without `--dir`, duta uses `./.duta` if it exists, otherwise `~/.config/duta`.
`--project <name>` and `--env <name>` open a project and environment directly.

## Keys

The focused pane lists its own keys along its bottom edge; the status bar shows
the keys that work everywhere. `?` shows all of them.

**Everywhere**

| Key | Action |
|---|---|
| `f` | Run (fetch) the selected request and show its response |
| `Ctrl+R` `Ctrl+S` `Ctrl+P` `Ctrl+E` | Fetch, save, projects, environments, also while typing in a field (where the letters type themselves) |
| `s` | Save the selected request (unsaved changes are marked `●`) |
| `p` / `n` | Switch or create a project / an environment (type to filter, `Ctrl+N` to create). While searching a response, `n` is "next match" |
| `Tab` | Move focus between the request list and the main pane |
| `r` | Switch the main pane between the request and the response (never runs) |
| `i` | Edit the URL in place, query string included (cursor at the end): `Enter` fetches, `Esc` just finishes |
| `u` | Revert the selected request's unsaved changes |
| `v` | Variables of the current environment |
| `?` / `q` | Help / quit (asks first if anything is unsaved) |

**Request list**

| Key | Action |
|---|---|
| `j` `k` `g` `G` | Move |
| `/` | Filter by name, method or URL (`Enter` keeps it, `Esc` clears it) |
| `a` | Add a request: name, method (`←`/`→` or a letter) and URL, or **paste a `curl` command** to fill it all in |
| `e` | Edit the request's name, method and URL (a new name renames the file) |
| `c` | Duplicate the request (a form pre-filled with `<name>_copy`, method and URL; everything else is copied) |
| `d` | Delete the request (asks first; removes its file and its `order:` entry) |
| `E` | Open the request file in `$VISUAL` / `$EDITOR` |
| `Enter` | Focus the main pane |

**Request view** (main pane)

| Key | Action |
|---|---|
| `j` `k` | Move between rows: query, headers, body, captures, settings |
| `Enter` | Edit the row in place (`Tab` switches name/value); on the body, open an editor |
| `a` / `d` | Add a row to the section / delete the row |
| `↓` `↑` then `Tab` | While typing a header: pick a suggested header name (`co` → `Content-Type`, `Cookie`…) or a known value (`application/json`, `Bearer {{token}}`…) |
| `t` | Body type: none → json → text → form |

**Response view** (main pane)

| Key | Action |
|---|---|
| `j` `k` `PgUp` `PgDn` `g` `G` | Scroll |
| `/`, `n` / `N` | Search (case-insensitive unless the query has a capital), next / previous match |
| `t` | Table view of a JSON response (`←`/`→` scroll) |
| `y` | Copy the body (the table as TSV in table view) |
| `z` | Full-screen body, so the terminal's mouse selection picks up only the body |
| `H` | Show / hide the response headers |
| `x` | Cancel a running request |

### From a cURL command

In the add form (`a`), paste a `curl …` command, for example from your browser's
dev tools (**Copy as cURL**) or an API's docs. duta fills in:
- the method and URL (the query goes into the Query section);
- a suggested name;
- the headers, the body (JSON, form or text), Basic auth (`-u`) and the timeout
  (`--max-time`).

Change anything before pressing `Enter`. Flags it can't represent (`-k`, file
uploads, …) are listed in the form. Pasting into the edit form (`e`) replaces that
request's headers and body.

## Projects on disk

```text
<workspace>/
└── todopad/
    ├── duta.yaml              # project defaults, default env, request order
    ├── envs/
    │   ├── dev.yaml           # variables per environment
    │   └── dev.secret.yaml    # secret values (gitignored)
    └── requests/
        └── get_todos.yaml
```

```yaml
# requests/get_todos.yaml
description: List todos
method: GET
url: https://{{server}}/todos
query:
  _limit: 5
headers:
  Authorization: Bearer {{token}}
capture:
  todo_id: $[0].id          # saved from the response for later requests
```

### Variables

`{{name}}` works in the URL, query, headers and body. Values are looked up in this
order:
1. values captured from responses;
2. secrets (`envs/<env>.secret.yaml`, or a `DUTA_<NAME>` shell variable);
3. the environment (`envs/<env>.yaml`);
4. project defaults (`duta.yaml`).

Built-ins: `{{$uuid}}`, `{{$timestamp}}`, `{{$now_iso}}`, and `{{$env.HOME}}` for
shell variables. In a JSON body, `"{{n:json}}"` inserts a number, boolean or object
rather than a string.

Values you set in the Variables panel (`v`) are saved to the environment's file, or
to its `.secret.yaml` for names listed under `secrets:`. Only that one line
changes, so comments stay. Captured values last for the session.

## Importing from Postman or OpenAPI

Press `p`, then `Ctrl+N` (new project), and `Tab` to **Import from**. Give it
one of these, or a folder of them (leave the name empty to use the collection's):
- a **Postman collection** (Export → Collection v2.1), with any environment
  exports next to it;
- an **OpenAPI 3** or **Swagger 2** spec, as JSON or YAML.

From Postman, duta converts:
- requests, with folders flattened into names like `users_get_user`;
- headers, query, bodies (JSON, text, form, GraphQL);
- bearer, API-key and simple Basic auth;
- collection variables and environments (secrets go to `.secret.yaml`);
- simple `pm.environment.set("x", pm.response.json()…)` test scripts, which become
  captures.

From OpenAPI, each operation becomes a request (`{{baseUrl}}/path`) and each
server an environment:
- required parameters and bodies are filled from the spec's examples, or built
  from its schemas;
- security becomes an auth header whose value (`token`, …) you set with `v`.

Anything that couldn't be converted is listed in `import-notes.txt` in the new
project. Try it with the samples in `examples/postman/` and `examples/openapi/`.

## Known gaps

- **Comments in request files are lost** when duta saves them; use `E` to edit a
  file by hand. Environment files keep their comments.
- **External file changes need a restart:** there is no reload key yet. `E`
  reloads automatically.
- **Captured values are not kept between sessions:** run the login again, or set
  the value with `v`.
- **No option to skip TLS certificate checks.** The operating system's trusted
  certificates and proxy settings are used.

## Workspace layout

| Crate | Purpose |
|---|---|
| `crates/duta-core` | Projects, environments, variables, imports and the HTTP runner. No UI code. |
| `crates/duta-tui` | The ratatui front end (binary `duta`). |

Design and implementation notes are in [`docs/tech-spec.md`](docs/tech-spec.md).
Logs go to a daily file under your state or cache directory (`duta/duta.log.*`);
set the level with `DUTA_LOG=debug`.

## Development

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

View tests use [insta](https://insta.rs) snapshots. After an intentional UI change,
review the diffs with `cargo insta review`, or regenerate them with
`INSTA_UPDATE=always cargo test`.

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT), at your option.
