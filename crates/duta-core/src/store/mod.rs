//! Reading and writing workspaces, projects, environments and requests on disk.
//!
//! ```text
//! <workspace>/
//! └── <project>/
//!     ├── duta.yaml
//!     ├── envs/<env>.yaml, <env>.secret.yaml
//!     └── requests/<request>.yaml
//! ```

mod create;
mod discover;
mod load;
mod request;
mod vars_file;

pub use create::{create_env, create_project, validate_name};
pub use discover::{default_root, discover, resolve_root, scan};
pub use load::load_project;
pub use request::{create_request, delete_request, rename_request, save_request};
pub use vars_file::set_env_var;

pub const MANIFEST: &str = "duta.yaml";
pub const ENVS_DIR: &str = "envs";
pub const REQUESTS_DIR: &str = "requests";
pub const SECRET_SUFFIX: &str = ".secret";
