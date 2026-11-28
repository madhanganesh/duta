//! Events: everything that can change [`AppState`](crate::state::AppState).
//!
//! Background tasks never touch the state. They send an [`Event`] to the UI loop
//! instead.

use std::path::PathBuf;
use std::time::Duration;

use duta_core::http::Response;
use duta_core::model::{Project, ProjectRef, RequestSpec};
use duta_core::{HttpError, StoreError};

use futures::StreamExt;
use ratatui::crossterm::event::{Event as CtEvent, EventStream, KeyEventKind};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;

use crate::state::RunId;

/// An input to [`update`](crate::update::update).
#[derive(Debug)]
pub enum Event {
    /// A terminal event: key, paste or resize.
    Term(CtEvent),
    /// A periodic tick that drives spinners and elapsed timers.
    Tick,
    ProjectLoaded {
        dir: PathBuf,
        result: Result<Box<Project>, StoreError>,
    },
    /// A request file was deleted.
    RequestDeleted {
        name: String,
        result: Result<(), StoreError>,
    },
    /// A request file was renamed.
    RequestRenamed {
        old: String,
        new: String,
        result: Result<PathBuf, StoreError>,
    },
    /// A sent request finished.
    Http {
        run: RunId,
        request: String,
        result: Result<Box<Response>, HttpError>,
    },
    ProjectCreated(Result<ProjectRef, StoreError>),
    /// A project was created from Postman exports.
    ProjectImported(Result<duta_core::import::ImportReport, StoreError>),
    RequestCreated {
        name: String,
        result: Result<PathBuf, StoreError>,
    },
    /// A request file was written; `spec` is what was saved.
    Saved {
        name: String,
        spec: Box<RequestSpec>,
        result: Result<(), StoreError>,
    },
    /// A variable was written to (or removed from) an env file.
    VariableSaved {
        name: String,
        removed: bool,
        result: Result<PathBuf, StoreError>,
    },
    /// Text was copied to the clipboard (`Ok(how)`), or copying failed.
    Copied {
        bytes: usize,
        result: Result<&'static str, String>,
    },
    /// The external editor exited.
    EditorClosed {
        path: PathBuf,
        result: Result<(), String>,
    },
    EnvCreated {
        name: String,
        result: Result<PathBuf, StoreError>,
    },
}

/// How often [`Event::Tick`] fires.
pub const TICK_RATE: Duration = Duration::from_millis(100);

/// Forwards terminal input to the loop. Abort the returned task to stop reading
/// stdin, for example while an external editor runs.
pub fn spawn_input(tx: mpsc::Sender<Event>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut stream = EventStream::new();
        while let Some(next) = stream.next().await {
            match next {
                // Windows also reports key releases and repeats; act on presses only.
                Ok(CtEvent::Key(k)) if k.kind != KeyEventKind::Press => continue,
                Ok(ev) => {
                    if tx.send(Event::Term(ev)).await.is_err() {
                        break; // the loop has exited
                    }
                }
                Err(e) => {
                    tracing::error!("terminal input error: {e}");
                    break;
                }
            }
        }
    })
}

/// Sends [`Event::Tick`] every [`TICK_RATE`].
pub fn spawn_ticker(tx: mpsc::Sender<Event>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(TICK_RATE);
        interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            if tx.send(Event::Tick).await.is_err() {
                break;
            }
        }
    })
}
