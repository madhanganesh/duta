//! The ratatui front end for **duta**.
//!
//! Architecture (see `docs/tech-spec.md` §8 and §21–25): the UI loop in [`app`] owns
//! the [`state::AppState`]. Everything else communicates with it by sending
//! [`event::Event`]s over a channel. [`update::update`] applies an event to the state
//! and returns [`effect::Effect`]s, which the [`effect::EffectRunner`] carries out.
//! [`view::view`] renders the state. Both `update` and `view` are free of I/O.
//! Keys become [`action::Action`]s through the [`keymap`].

pub mod action;
pub mod app;
pub mod cli;
pub mod clipboard;
pub mod effect;
pub mod event;
pub mod keymap;
pub mod logging;
pub mod startup;
pub mod state;
pub mod suggest;
pub mod terminal;
pub mod update;
pub mod view;
