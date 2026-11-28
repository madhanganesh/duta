//! Core library for **duta**, a terminal API client.
//!
//! This crate holds everything that is independent of the user interface: loading
//! collections and environments, resolving `{{variables}}`, running HTTP requests and
//! modelling responses. It contains no UI code and never spawns tasks.
//!
//! - [`model`]: projects, environments and request specs.
//! - [`store`]: finding, loading and creating them on disk.
//! - [`vars`]: `{{templates}}`, variable scopes and request resolution.
//! - [`http`]: the HTTP runner and the response model.
//! - [`capture`]: extracting response values into runtime variables.
//! - [`import`]: converting Postman collections and environments.

pub mod capture;
pub mod error;
pub mod http;
pub mod import;
pub mod model;
pub mod store;
pub mod vars;

pub use error::{CaptureError, HttpError, ResolveError, StoreError, TemplateError};
pub use model::{
    Body, Environment, Method, Project, ProjectManifest, ProjectRef, RequestSlot, RequestSpec,
    Scalar, Workspace,
};

/// The version of `duta-core`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
