//! Data model: projects, environments and requests as stored on disk.

mod env;
mod project;
mod request;
mod scalar;

pub use env::{EnvFile, Environment, SecretFile};
pub use project::{Project, ProjectManifest, ProjectRef, Workspace};
pub use request::{Body, Method, RequestSlot, RequestSpec};
pub use scalar::Scalar;
