# Changelog

## Unreleased

- **Header suggestions** in the request view: typing a header name lists matching
  common headers (`co` → `Connection`, `Content-Type`, `Cookie`…), and the value
  field lists well-known values (`Content-Type`, `Accept`, `Authorization`,
  `Cache-Control`…). `↓`/`↑` choose, `Tab` or `Enter` take.
- **`Enter` in the URL field (`i`) fetches** with the edited URL; `Esc` finishes
  without fetching. While the URL is edited, only the URL bar shows as focused.
- **Status bars in fields and popups list only their own keys** (no more `^S`,
  `^P`, `^E` there); the `Ctrl+` keys are in help.
- **Single-key save, projects and environments:** `s` saves, `p` opens projects,
  `n` opens environments (`n` stays "next match" while searching a response). The
  `Ctrl+S` / `Ctrl+P` / `Ctrl+E` versions still work, including inside text fields.
- **`f` runs (fetches) the request**, from the request list, either view of the
  main pane, or the full-screen response. `Ctrl+R` still runs, and is the key to
  use inside a text field, where `f` types an `f`.
- **Duplicate a request** with `c` in the request list: the request form opens
  with `<name>_copy` and the same method and URL; the copy gets the headers, body,
  captures and settings too, including unsaved changes.
- **Delete a request** with `d` in the request list (asks first). Its file and its
  entry in `duta.yaml`'s `order:` list are removed, keeping the manifest's
  comments.
- **Paste a cURL command** into the add (`a`) or edit (`e`) form to fill in a
  request: method, URL and query, headers, body, Basic auth and timeout. It
  understands browsers' Copy as cURL output (line continuations, `$'…'` quoting).

## 0.1.0

The first release: a keyboard-driven terminal API client.

- **Projects as files:** projects, environments, secrets and requests are plain
  YAML in a workspace directory. Several projects per workspace, switched with
  `Ctrl+P`; environments with `Ctrl+E`.
- **Running requests:** `Ctrl+R` runs; `r` switches between the request and the
  response. In-flight requests can be cancelled, and the last ten runs of each
  request are kept for the session.
- **Responses:** pretty-printed, highlighted JSON. Search (`/`), a table view
  (`t`), copy (`y`, TSV in table view), full-screen (`z`) and headers (`H`).
- **Variables:** `{{var}}` templates with project, environment, secret and
  captured values; built-ins (`$uuid`, `$timestamp`, `$now_iso`, `$env.X`);
  typed JSON values (`{{x:json}}`).
- **Chaining:** `capture:` rules (JSONPath, response headers, status) save values
  from successful responses for later requests.
- **Variables panel** (`v`): every variable with its source. Values are saved to
  the environment files, and only the changed line is touched.
- **Editing in the app:** a request form (`a`, `e`) for name, method and URL;
  in-place URL editing (`i`); an editable request view for query, headers, body
  (with a multi-line editor), captures, description and timeout. Unsaved changes
  are marked and saved atomically with `Ctrl+S`; `E` opens the file in `$EDITOR`.
- **Import:** Postman collections (v2.0 / v2.1) with environment exports, and
  OpenAPI 3 / Swagger 2 specs (JSON or YAML), with notes on anything not
  converted.
- **Navigation:** a request list filter (`/`), per-pane key hints, a help screen
  (`?`), and a prompt to save or discard unsaved changes on quit.
