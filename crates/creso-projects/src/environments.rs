//! Named development environments per project (Environment Manager).
//!
//! An environment is a named set of environment variables (`Staging`, `Production`, …) that the
//! user can switch for a project. Only *new* processes started for that project see the active
//! environment; running processes keep the variables they were started with.
//!
//! # Precedence
//!
//! From lowest to highest, a new process sees:
//!
//! 1. the variables CresoEdit inherited (from the login shell or the desktop session),
//! 2. the active environment, when it applies to that kind of process ([`LaunchTargets`]:
//!    new terminals and tasks by default, AI agents only after an explicit opt-in),
//! 3. variables given for that one process, such as a task's `[task.env]` table.
//!
//! Git and formatters never see an environment.
//!
//! # Storage and secrets
//!
//! Definitions live in the app's data directory (one folder per project), never in the project
//! itself, so they are not committed. Values marked as secret are stored apart from the
//! definitions in an owner-only file and are redacted from `Debug` output, so they stay out of
//! logs. Values are plain text: reading a definition or importing a `.env` file never runs a
//! shell or expands `$VAR`, `${VAR}`, `$(…)` or backticks.

mod dotenv;
mod model;
mod store;

pub use dotenv::{DotEnvImport, DotEnvIssue, import_name_for, parse_dotenv};
pub use model::{
    ENVIRONMENT_COLORS, EnvVar, Environment, EnvironmentError, EnvironmentSet, LaunchTarget,
    LaunchTargets, is_production_name, is_valid_env_key, looks_secret, merge_env, parse_hex_color,
};
pub use store::{EnvironmentStore, StoreError};
