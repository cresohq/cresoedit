//! Pure parts of the MCP server editor in Settings → MCP Servers: turning the text fields into a
//! server, and which secrets a save stores, keeps, or deletes.

#[cfg(test)]
mod tests;

use creso_core::user_mcp::{
    UserMcpEnv, UserMcpServer, valid_env_name, valid_env_value, validate_save,
};

/// What the editor's fields hold.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FormText {
    pub(crate) key: String,
    pub(crate) command: String,
    /// One argument per line.
    pub(crate) args: String,
    /// One `NAME=value` per line.
    pub(crate) env: String,
    /// One `NAME=value` per line; a bare `NAME` keeps the stored secret.
    pub(crate) secrets: String,
}

impl FormText {
    /// The fields of `server`, for editing it. Secret values are never shown: only their names.
    pub(crate) fn of(server: &UserMcpServer) -> Self {
        let lines = |secret: bool| {
            server
                .env
                .iter()
                .filter(|variable| variable.secret == secret)
                .map(|variable| {
                    if secret {
                        variable.name.clone()
                    } else {
                        format!("{}={}", variable.name, variable.value)
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        Self {
            key: server.key.clone(),
            command: server.command.clone(),
            args: server.args.join("\n"),
            env: lines(false),
            secrets: lines(true),
        }
    }
}

/// What saving the editor does with secrets, run off the UI thread.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct SecretPlan {
    /// The key before the edit, when it changed: kept secrets move from there.
    pub(crate) renamed_from: Option<String>,
    pub(crate) key: String,
    /// New values to store.
    pub(crate) store: Vec<(String, String)>,
    /// Names whose stored value stays.
    pub(crate) keep: Vec<String>,
    /// Names whose stored value is deleted.
    pub(crate) remove: Vec<String>,
}

impl std::fmt::Debug for SecretPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let stored: Vec<&str> = self.store.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("SecretPlan")
            .field("renamed_from", &self.renamed_from)
            .field("key", &self.key)
            .field("store", &stored)
            .field("keep", &self.keep)
            .field("remove", &self.remove)
            .finish()
    }
}

/// A server ready to save and what happens to its secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Parsed {
    pub(crate) server: UserMcpServer,
    pub(crate) secrets: SecretPlan,
}

/// Lines of `text` without surrounding blanks, skipping empty ones.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|line| !line.is_empty())
}

/// Builds the server from `text`, limited to `project` (`None`: every project), to replace
/// `original` (`None`: a new server) in `servers`.
///
/// # Errors
/// Returns the message the editor shows.
pub(crate) fn parse(
    text: &FormText,
    project: Option<String>,
    original: Option<&UserMcpServer>,
    servers: &[UserMcpServer],
) -> Result<Parsed, String> {
    let mut env = Vec::new();
    for line in lines(&text.env) {
        let Some((name, value)) = line.split_once('=') else {
            return Err(format!("Write each variable as NAME=value: “{line}”."));
        };
        env.push(UserMcpEnv {
            name: name.trim().to_owned(),
            value: value.trim().to_owned(),
            secret: false,
        });
    }
    let stored_secret =
        |name: &str| original.is_some_and(|server| server.secret_names().any(|n| n == name));
    let mut plan = SecretPlan::default();
    for line in lines(&text.secrets) {
        let (name, value) = match line.split_once('=') {
            Some((name, value)) => (name.trim(), Some(value.trim())),
            None => (line, None),
        };
        if !valid_env_name(name) {
            return Err(format!(
                "“{name}” is not a variable name: use uppercase letters, digits, and underscores."
            ));
        }
        match value {
            Some(value) if !value.is_empty() => {
                if !valid_env_value(value) {
                    return Err(format!(
                        "The secret {name} must be a single line of at most 4096 bytes."
                    ));
                }
                plan.store.push((name.to_owned(), value.to_owned()));
            }
            _ if stored_secret(name) => plan.keep.push(name.to_owned()),
            _ => return Err(format!("Enter a value for the secret {name} (NAME=value).")),
        }
        env.push(UserMcpEnv {
            name: name.to_owned(),
            value: String::new(),
            secret: true,
        });
    }
    let server = UserMcpServer {
        key: text.key.trim().to_owned(),
        command: text.command.trim().to_owned(),
        args: lines(&text.args).map(str::to_owned).collect(),
        env,
        enabled: original.is_none_or(|server| server.enabled),
        project,
    };
    validate_save(servers, original.map(|server| server.key.as_str()), &server)
        .map_err(|error| error.to_string())?;
    if let Some(original) = original {
        plan.remove = original
            .secret_names()
            .filter(|name| !server.secret_names().any(|kept| kept == *name))
            .map(str::to_owned)
            .collect();
        plan.renamed_from = (original.key != server.key).then(|| original.key.clone());
    }
    plan.key.clone_from(&server.key);
    Ok(Parsed {
        server,
        secrets: plan,
    })
}

/// How the chosen scope reads in the editor and the list.
pub(crate) fn scope_label(project: Option<&str>) -> String {
    project.map_or_else(
        || String::from("All projects"),
        |folder| {
            let name = std::path::Path::new(folder).file_name().map_or_else(
                || folder.to_owned(),
                |name| name.to_string_lossy().into_owned(),
            );
            format!("Only {name}")
        },
    )
}
