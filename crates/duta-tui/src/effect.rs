//! Effects: side effects that [`update`](crate::update::update) asks for. The
//! [`EffectRunner`] carries them out, typically by spawning a task that reports back
//! with an [`Event`].

use std::collections::HashMap;
use std::path::PathBuf;

use duta_core::http::Runner;
use duta_core::model::RequestSpec;
use duta_core::store;
use duta_core::vars::ResolvedRequest;
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::event::Event;
use crate::state::RunId;

/// A side effect requested by `update`.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    LoadProject(PathBuf),
    /// Send a request; the result arrives as [`Event::Http`].
    SendHttp {
        run: RunId,
        request: String,
        req: Box<ResolvedRequest>,
    },
    /// Abort an in-flight request. No event follows.
    Cancel(RunId),
    CreateProject {
        root: PathBuf,
        name: String,
    },
    /// Create a project from Postman exports.
    Import {
        root: PathBuf,
        /// `None`: named after the collection.
        name: Option<String>,
        sources: String,
    },
    CreateEnv {
        dir: PathBuf,
        name: String,
    },
    CreateRequest {
        dir: PathBuf,
        name: String,
        spec: Box<RequestSpec>,
    },
    DeleteRequest {
        dir: PathBuf,
        name: String,
        file: PathBuf,
    },
    RenameRequest {
        dir: PathBuf,
        old: String,
        new: String,
    },
    SaveRequest {
        name: String,
        file: PathBuf,
        spec: Box<RequestSpec>,
    },
    /// Set (`Some`) or remove (`None`) a variable in an env file.
    SetVariable {
        dir: PathBuf,
        env: String,
        name: String,
        value: Option<String>,
        secret: bool,
    },
    /// Copy text to the system clipboard.
    Copy(String),
    /// Suspend the TUI and edit a file in `$VISUAL` / `$EDITOR`.
    OpenInEditor(PathBuf),
    /// Leave the event loop and exit.
    Quit,
}

/// What the loop should do after an effect has run.
#[derive(Debug, PartialEq, Eq)]
pub enum Control {
    Continue,
    Quit,
    /// The loop must hand the terminal to an editor for this file.
    Editor(PathBuf),
}

/// Runs effects. It is owned by the loop and never shared.
pub struct EffectRunner {
    tx: mpsc::Sender<Event>,
    http: Runner,
    inflight: HashMap<RunId, AbortHandle>,
}

impl EffectRunner {
    pub fn new(tx: mpsc::Sender<Event>, http: Runner) -> Self {
        Self {
            tx,
            http,
            inflight: HashMap::new(),
        }
    }

    pub fn run(&mut self, effect: Effect) -> Control {
        match effect {
            Effect::LoadProject(dir) => self.blocking(move || Event::ProjectLoaded {
                result: store::load_project(&dir).map(Box::new),
                dir,
            }),
            Effect::SendHttp { run, request, req } => {
                tracing::info!(run, request, "send {}", req.summary());
                let (tx, http) = (self.tx.clone(), self.http.clone());
                let task = tokio::spawn(async move {
                    let result = http.send(*req).await.map(Box::new);
                    match &result {
                        Ok(r) => tracing::info!(run, status = r.status, "response"),
                        Err(e) => tracing::warn!(run, "request failed: {e}"),
                    }
                    let _ = tx
                        .send(Event::Http {
                            run,
                            request,
                            result,
                        })
                        .await;
                });
                self.inflight.insert(run, task.abort_handle());
            }
            Effect::Cancel(run) => {
                if let Some(task) = self.inflight.remove(&run) {
                    tracing::info!(run, "cancelled");
                    task.abort();
                }
            }
            Effect::CreateProject { root, name } => {
                self.blocking(move || Event::ProjectCreated(store::create_project(&root, &name)))
            }
            Effect::Import {
                root,
                name,
                sources,
            } => self.blocking(move || {
                Event::ProjectImported(duta_core::import::import_project(
                    &root,
                    name.as_deref(),
                    &sources,
                ))
            }),
            Effect::CreateEnv { dir, name } => self.blocking(move || Event::EnvCreated {
                result: store::create_env(&dir, &name),
                name,
            }),
            Effect::CreateRequest { dir, name, spec } => {
                self.blocking(move || Event::RequestCreated {
                    result: store::create_request(&dir, &name, &spec),
                    name,
                })
            }
            Effect::DeleteRequest { dir, name, file } => {
                self.blocking(move || Event::RequestDeleted {
                    result: store::delete_request(&dir, &name, &file),
                    name,
                })
            }
            Effect::RenameRequest { dir, old, new } => {
                self.blocking(move || Event::RequestRenamed {
                    result: store::rename_request(&dir, &old, &new),
                    old,
                    new,
                })
            }
            Effect::SaveRequest { name, file, spec } => self.blocking(move || Event::Saved {
                result: store::save_request(&file, &spec),
                name,
                spec,
            }),
            Effect::SetVariable {
                dir,
                env,
                name,
                value,
                secret,
            } => self.blocking(move || Event::VariableSaved {
                result: store::set_env_var(&dir, &env, &name, value.as_deref(), secret),
                removed: value.is_none(),
                name,
            }),
            Effect::Copy(text) => {
                // On the loop's thread: an OSC 52 fallback writes to the terminal and
                // must not interleave with a draw.
                let result = crate::clipboard::copy(&text);
                let _ = self.tx.try_send(Event::Copied {
                    bytes: text.len(),
                    result,
                });
            }
            Effect::OpenInEditor(path) => return Control::Editor(path),
            Effect::Quit => return Control::Quit,
        }
        Control::Continue
    }

    /// Forgets a run whose result has arrived.
    pub fn finished(&mut self, run: RunId) {
        self.inflight.remove(&run);
    }

    /// Runs file-system work off the async runtime and posts its result as an event.
    fn blocking(&self, work: impl FnOnce() -> Event + Send + 'static) {
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let _ = tx.blocking_send(work());
        });
    }
}
