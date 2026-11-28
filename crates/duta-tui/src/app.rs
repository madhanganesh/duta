//! The event loop. It owns the [`AppState`] and is the only place that mutates it.

use duta_core::http::{Runner, RunnerConfig};
use ratatui::DefaultTerminal;
use tokio::sync::mpsc;

use crate::effect::{Control, Effect, EffectRunner};
use crate::event::{self, Event};
use crate::state::AppState;
use crate::update::update;
use crate::view::view;

/// Capacity of the event channel. Producers wait when it is full.
const CHANNEL_CAPACITY: usize = 256;

pub async fn run(mut terminal: DefaultTerminal, mut state: AppState) -> anyhow::Result<()> {
    let (tx, mut rx) = mpsc::channel::<Event>(CHANNEL_CAPACITY);
    let mut effects = EffectRunner::new(tx.clone(), Runner::new(RunnerConfig::default())?);
    let mut input = event::spawn_input(tx.clone());
    let ticker = event::spawn_ticker(tx.clone());

    if let Ok(size) = terminal.size() {
        state.size = (size.width, size.height);
    }

    let result = async {
        draw(&mut terminal, &mut state)?;
        while let Some(ev) = rx.recv().await {
            // Apply everything that is already queued, then draw once.
            let mut pending: Vec<Effect> = handle(&mut effects, &mut state, ev);
            while let Ok(ev) = rx.try_recv() {
                pending.extend(handle(&mut effects, &mut state, ev));
            }
            for effect in pending {
                match effects.run(effect) {
                    Control::Continue => {}
                    Control::Quit => return Ok(()),
                    Control::Editor(path) => {
                        // Stop reading stdin first, or the input task steals the
                        // editor's keystrokes.
                        input.abort();
                        let _ = (&mut input).await;
                        crate::terminal::suspend();
                        let result = crate::terminal::edit(&path).await;
                        crate::terminal::resume(&mut terminal)?;
                        input = event::spawn_input(tx.clone());
                        state.dirty = true;
                        let _ = tx.send(Event::EditorClosed { path, result }).await;
                    }
                }
            }
            draw(&mut terminal, &mut state)?;
        }
        Ok(())
    }
    .await;

    input.abort();
    ticker.abort();
    result
}

fn handle(effects: &mut EffectRunner, state: &mut AppState, ev: Event) -> Vec<Effect> {
    if let Event::Http { run, .. } = &ev {
        effects.finished(*run);
    }
    update(state, ev)
}

fn draw(terminal: &mut DefaultTerminal, state: &mut AppState) -> anyhow::Result<()> {
    if std::mem::take(&mut state.dirty) {
        terminal.draw(|frame| view(state, frame))?;
    }
    Ok(())
}
