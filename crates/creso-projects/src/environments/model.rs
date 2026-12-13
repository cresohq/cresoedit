//! Environment model: variables, environments, the per-project set, validation and precedence.

use std::fmt;

use thiserror::Error;

/// Preset colors offered for environments (`(name, #RRGGBB)`); new environments cycle through
/// them. Any other `#RRGGBB` value is accepted as a custom color.
pub const ENVIRONMENT_COLORS: &[(&str, &str)] = &[
    ("Blue", "#3B82F6"),
    ("Green", "#22C55E"),
    ("Amber", "#F59E0B"),
    ("Purple", "#A855F7"),
    ("Pink", "#EC4899"),
    ("Teal", "#14B8A6"),
    ("Gray", "#6B7280"),
    ("Red", "#EF4444"),
];

/// Color used for production-like environments when they are created.
const PRODUCTION_COLOR: &str = "#EF4444";

/// One variable of an environment.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct EnvVar {
    /// Variable name (`[A-Za-z_][A-Za-z0-9_]*`).
    pub key: String,
    /// Literal value; never expanded by a shell.
    pub value: String,
    /// Secret values are masked in the UI, stored apart from the definitions, and never logged.
    pub secret: bool,
}

impl EnvVar {
    /// A plain (non-secret) variable.
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
            secret: false,
        }
    }

    /// A secret variable.
    pub fn secret(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            secret: true,
            ..Self::new(key, value)
        }
    }
}

impl fmt::Debug for EnvVar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value: &dyn fmt::Debug = if self.secret {
            &"<redacted>"
        } else {
            &self.value
        };
        f.debug_struct("EnvVar")
            .field("key", &self.key)
            .field("value", value)
            .field("secret", &self.secret)
            .finish()
    }
}

/// Kinds of new processes an environment can apply to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchTarget {
    /// A new shell tab of the built-in terminal.
    Terminal,
    /// A saved task (Run Task).
    Task,
    /// A new or reconnected AI agent process.
    Agent,
}

/// Which new processes an environment applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchTargets {
    /// New terminal tabs (default on).
    pub terminals: bool,
    /// Tasks (default on).
    pub tasks: bool,
    /// AI agents (default off: needs an explicit opt-in).
    pub agents: bool,
}

impl Default for LaunchTargets {
    fn default() -> Self {
        Self {
            terminals: true,
            tasks: true,
            agents: false,
        }
    }
}

impl LaunchTargets {
    /// `true` when processes of `target` get the environment.
    pub const fn applies_to(self, target: LaunchTarget) -> bool {
        match target {
            LaunchTarget::Terminal => self.terminals,
            LaunchTarget::Task => self.tasks,
            LaunchTarget::Agent => self.agents,
        }
    }
}

/// A named set of variables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Environment {
    /// Stable id (survives renames; keys the stored secrets).
    pub id: String,
    /// Display name, unique within the project (case-insensitive).
    pub name: String,
    /// Indicator color as `#RRGGBB`.
    pub color: String,
    /// Variables in display order; keys are unique.
    pub vars: Vec<EnvVar>,
    /// Processes the environment applies to.
    pub targets: LaunchTargets,
}

impl Environment {
    /// `true` when the name marks a production environment (switching to it asks first).
    pub fn is_production(&self) -> bool {
        is_production_name(&self.name)
    }

    /// Variables for a new process of `target`; empty when the environment does not apply to it.
    pub fn launch_vars(&self, target: LaunchTarget) -> Vec<(String, String)> {
        if !self.targets.applies_to(target) {
            return Vec::new();
        }
        self.vars
            .iter()
            .map(|var| (var.key.clone(), var.value.clone()))
            .collect()
    }

    /// `true` when at least one variable is secret.
    pub fn has_secrets(&self) -> bool {
        self.vars.iter().any(|var| var.secret)
    }
}

/// Errors from editing or validating environments.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum EnvironmentError {
    /// The environment name is empty after trimming.
    #[error("environment name must not be empty")]
    EmptyName,
    /// Another environment already uses this name.
    #[error("an environment named \"{0}\" already exists")]
    DuplicateName(String),
    /// A variable name is not `[A-Za-z_][A-Za-z0-9_]*`.
    #[error(
        "\"{0}\" is not a valid variable name (letters, digits and _, not starting with a digit)"
    )]
    InvalidKey(String),
    /// The same variable appears twice in one environment.
    #[error("variable \"{0}\" is defined twice")]
    DuplicateKey(String),
    /// A value contains a NUL byte, which no process environment can hold.
    #[error("the value of \"{0}\" contains a NUL character")]
    InvalidValue(String),
    /// The color is not `#RRGGBB`.
    #[error("\"{0}\" is not a color (use #RRGGBB)")]
    InvalidColor(String),
    /// No environment has this id.
    #[error("unknown environment")]
    Unknown,
}

/// All environments of one project and the selected one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EnvironmentSet {
    /// Environments in display order.
    pub environments: Vec<Environment>,
    /// Id of the active environment; `None` uses only the inherited variables.
    pub active: Option<String>,
}

impl EnvironmentSet {
    /// `true` when no environment is defined (the status bar indicator is hidden).
    pub const fn is_empty(&self) -> bool {
        self.environments.is_empty()
    }

    /// The environment with `id`.
    pub fn get(&self, id: &str) -> Option<&Environment> {
        self.environments.iter().find(|env| env.id == id)
    }

    /// The active environment, if any.
    pub fn active_environment(&self) -> Option<&Environment> {
        self.active.as_deref().and_then(|id| self.get(id))
    }

    /// Variables of the active environment for a new process of `target`.
    pub fn launch_vars(&self, target: LaunchTarget) -> Vec<(String, String)> {
        self.active_environment()
            .map_or_default(|env| env.launch_vars(target))
    }

    /// Activates `id`, or returns to the inherited variables with `None`.
    ///
    /// # Errors
    ///
    /// [`EnvironmentError::Unknown`] when no environment has `id`.
    pub fn select(&mut self, id: Option<&str>) -> Result<(), EnvironmentError> {
        if let Some(id) = id
            && self.get(id).is_none()
        {
            return Err(EnvironmentError::Unknown);
        }
        self.active = id.map(str::to_owned);
        Ok(())
    }

    /// `true` when switching to `id` must be confirmed first: the target is a production
    /// environment that is not active yet.
    pub fn switch_needs_confirmation(&self, id: Option<&str>) -> bool {
        let Some(id) = id else {
            return false;
        };
        self.active.as_deref() != Some(id) && self.get(id).is_some_and(Environment::is_production)
    }

    /// Adds an empty environment called `name` (made unique) and returns its id.
    pub fn add(&mut self, name: &str) -> String {
        let name = self.unique_name(name);
        let color = if is_production_name(&name) {
            PRODUCTION_COLOR.to_owned()
        } else {
            self.next_color()
        };
        let id = self.next_id();
        self.environments.push(Environment {
            id: id.clone(),
            name,
            color,
            vars: Vec::new(),
            targets: LaunchTargets::default(),
        });
        id
    }

    /// Adds an environment called `name` (made unique) with `vars` and returns its id.
    pub fn add_with_vars(&mut self, name: &str, vars: Vec<EnvVar>) -> String {
        let id = self.add(name);
        if let Some(env) = self.environments.iter_mut().find(|env| env.id == id) {
            env.vars = vars;
        }
        id
    }

    /// Copies environment `id` (as "`name` copy") right after it and returns the new id.
    ///
    /// # Errors
    ///
    /// [`EnvironmentError::Unknown`] when no environment has `id`.
    pub fn duplicate(&mut self, id: &str) -> Result<String, EnvironmentError> {
        let index = self
            .environments
            .iter()
            .position(|env| env.id == id)
            .ok_or(EnvironmentError::Unknown)?;
        let source = self
            .environments
            .get(index)
            .cloned()
            .ok_or(EnvironmentError::Unknown)?;
        let copy = Environment {
            id: self.next_id(),
            name: self.unique_name(&format!("{} copy", source.name)),
            ..source
        };
        let new_id = copy.id.clone();
        self.environments.insert(index + 1, copy);
        Ok(new_id)
    }

    /// Removes environment `id`; removing the active one returns to the inherited variables.
    ///
    /// # Errors
    ///
    /// [`EnvironmentError::Unknown`] when no environment has `id`.
    pub fn remove(&mut self, id: &str) -> Result<(), EnvironmentError> {
        let before = self.environments.len();
        self.environments.retain(|env| env.id != id);
        if self.environments.len() == before {
            return Err(EnvironmentError::Unknown);
        }
        if self.active.as_deref() == Some(id) {
            self.active = None;
        }
        Ok(())
    }

    /// Replaces the environment with the same id after validating it against the others.
    ///
    /// # Errors
    ///
    /// [`EnvironmentError::Unknown`] for an unknown id, or the first validation error.
    pub fn update(&mut self, mut env: Environment) -> Result<(), EnvironmentError> {
        trim_in_place(&mut env.name);
        for var in &mut env.vars {
            trim_in_place(&mut var.key);
        }
        validate_environment(&env)?;
        if self
            .environments
            .iter()
            .any(|other| other.id != env.id && same_name(&other.name, &env.name))
        {
            return Err(EnvironmentError::DuplicateName(env.name));
        }
        let slot = self
            .environments
            .iter_mut()
            .find(|other| other.id == env.id)
            .ok_or(EnvironmentError::Unknown)?;
        *slot = env;
        Ok(())
    }

    /// Validates every environment and name uniqueness.
    ///
    /// # Errors
    ///
    /// The first [`EnvironmentError`] found.
    pub fn validate(&self) -> Result<(), EnvironmentError> {
        for (index, env) in self.environments.iter().enumerate() {
            validate_environment(env)?;
            if self
                .environments
                .iter()
                .take(index)
                .any(|other| same_name(&other.name, &env.name))
            {
                return Err(EnvironmentError::DuplicateName(env.name.clone()));
            }
        }
        Ok(())
    }

    /// `name` (trimmed, or "Environment" when blank), suffixed with " 2", " 3", … until no other
    /// environment uses it.
    pub fn unique_name(&self, name: &str) -> String {
        let base = match name.trim() {
            "" => "Environment",
            trimmed => trimmed,
        };
        let taken = |candidate: &str| {
            self.environments
                .iter()
                .any(|env| same_name(&env.name, candidate))
        };
        if !taken(base) {
            return base.to_owned();
        }
        // With n environments, one of the n + 1 suffixes 2..=n+2 is always free.
        (2..=self.environments.len() + 2)
            .map(|n| format!("{base} {n}"))
            .find(|candidate| !taken(candidate))
            .unwrap_or_else(|| base.to_owned())
    }

    fn next_id(&self) -> String {
        let next = self
            .environments
            .iter()
            .filter_map(|env| env.id.strip_prefix("env-")?.parse::<u64>().ok())
            .max()
            .map_or(1, |max| max.saturating_add(1));
        format!("env-{next}")
    }

    fn next_color(&self) -> String {
        let palette_len = ENVIRONMENT_COLORS.len().saturating_sub(1).max(1);
        let index = self.environments.len() % palette_len;
        ENVIRONMENT_COLORS
            .get(index)
            .map_or_else(|| "#3B82F6".to_owned(), |(_, hex)| (*hex).to_owned())
    }
}

fn trim_in_place(text: &mut String) {
    let end = text.trim_end().len();
    text.truncate(end);
    let start = text.len() - text.trim_start().len();
    text.drain(..start);
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

fn validate_environment(env: &Environment) -> Result<(), EnvironmentError> {
    if env.name.trim().is_empty() {
        return Err(EnvironmentError::EmptyName);
    }
    if parse_hex_color(&env.color).is_none() {
        return Err(EnvironmentError::InvalidColor(env.color.clone()));
    }
    for (index, var) in env.vars.iter().enumerate() {
        if !is_valid_env_key(&var.key) {
            return Err(EnvironmentError::InvalidKey(var.key.clone()));
        }
        if var.value.contains('\0') {
            return Err(EnvironmentError::InvalidValue(var.key.clone()));
        }
        if env
            .vars
            .iter()
            .take(index)
            .any(|other| other.key == var.key)
        {
            return Err(EnvironmentError::DuplicateKey(var.key.clone()));
        }
    }
    Ok(())
}

/// `true` for a portable variable name: ASCII letters, digits and `_`, not starting with a digit.
pub fn is_valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `true` when `name` contains the word "prod" or "production" (any case), e.g. `Production`,
/// `prod-eu`, `Live (Prod)`.
pub fn is_production_name(name: &str) -> bool {
    name.split(|c: char| !c.is_alphanumeric())
        .any(|word| word.eq_ignore_ascii_case("prod") || word.eq_ignore_ascii_case("production"))
}

/// `true` when a variable name suggests a credential (`API_KEY`, `DB_PASSWORD`, `GITHUB_TOKEN`,
/// …); such variables are marked secret when imported.
pub fn looks_secret(key: &str) -> bool {
    const MARKERS: &[&str] = &[
        "SECRET",
        "TOKEN",
        "PASSWORD",
        "PASSWD",
        "PRIVATE",
        "CREDENTIAL",
        "API_KEY",
        "APIKEY",
        "ACCESS_KEY",
        "DSN",
    ];
    let upper = key.to_ascii_uppercase();
    upper.ends_with("_KEY") || MARKERS.iter().any(|marker| upper.contains(marker))
}

/// Parses `#RRGGBB` (case-insensitive) into its red, green and blue bytes.
pub fn parse_hex_color(raw: &str) -> Option<[u8; 3]> {
    let hex = raw.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |range: std::ops::Range<usize>| {
        hex.get(range)
            .and_then(|part| u8::from_str_radix(part, 16).ok())
    };
    Some([byte(0..2)?, byte(2..4)?, byte(4..6)?])
}

/// Applies `overrides` on top of `base`: a key present in both takes the override's value (at
/// the base's position); new keys are appended in order.
pub fn merge_env(
    base: &[(String, String)],
    overrides: &[(String, String)],
) -> Vec<(String, String)> {
    let mut merged: Vec<(String, String)> = base.to_vec();
    for (key, value) in overrides {
        match merged.iter_mut().find(|(existing, _)| existing == key) {
            Some(slot) => slot.1.clone_from(value),
            None => merged.push((key.clone(), value.clone())),
        }
    }
    merged
}

#[cfg(test)]
mod tests;
