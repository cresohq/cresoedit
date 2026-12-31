//! Formatters from language tools: which ones handle a file, which languages they cover (for
//! the formatter choice in Settings), and sending one formatting request.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use creso_core::formatter::choice::extension_formatter_id;
use creso_core::{ALL_LANGUAGES, DocumentId, LanguageId, Rope};
use creso_extension_api::language::FormatParams;
use creso_extensions::language_tools::{FormatRequest, LanguageTools};

use super::worker::Command;
use super::{WorkspaceCx, send_pending};
use crate::workspace::CresoWorkspace;

/// Prefix of a file type given as a language key in `[[language_tools]]`.
const LANGUAGE_PREFIX: &str = "language:";

/// A formatter from an extension that handles one file.
pub(crate) struct ExtensionFormatter {
    /// Choice id, `<extension>/<tool>`.
    pub(crate) id: String,
    /// Display name of the extension, for messages.
    pub(crate) name: &'static str,
    host: Arc<LanguageTools>,
    commands: async_channel::Sender<Command>,
    tool: String,
}

/// The answer of a formatting request: the new text, `None` when nothing changes, or why it
/// failed.
pub(crate) type FormatReply = async_channel::Receiver<Result<Option<String>, String>>;

/// Extension formatters for the file of `doc_id`, in inventory order. Empty without hosts.
pub(crate) fn formatters(ws: &CresoWorkspace, doc_id: DocumentId) -> Vec<ExtensionFormatter> {
    let hosts = &ws.extensions.language_tools.hosts;
    if hosts.is_empty() {
        return Vec::new();
    }
    let Some(doc) = ws.tabs.document(doc_id) else {
        return Vec::new();
    };
    let Some(path) = doc.path() else {
        return Vec::new();
    };
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let language = doc.language().syntax_key();
    hosts
        .iter()
        .filter_map(|host| {
            let tool = host.tools.formatting_tool(&name, language)?;
            Some(ExtensionFormatter {
                id: extension_formatter_id(host.tools.extension_id(), &tool.id),
                name: static_name(&host.name),
                host: Arc::clone(&host.tools),
                commands: host.commands.clone(),
                tool: tool.id.clone(),
            })
        })
        .collect()
}

/// What a formatting request needs besides the formatter.
pub(crate) struct FormatInput {
    pub(crate) path: String,
    pub(crate) language: &'static str,
    pub(crate) text: Rope,
    pub(crate) tab_size: usize,
    pub(crate) hard_tabs: bool,
    pub(crate) deadline: Duration,
}

/// Sends a formatting request. The tool that follows the document gets its waiting edits
/// first, so the request carries the document's handle and current revision.
pub(crate) fn send(
    ws: &mut CresoWorkspace,
    doc_id: DocumentId,
    formatter: ExtensionFormatter,
    input: FormatInput,
    cx: &WorkspaceCx<'_>,
) -> Option<FormatReply> {
    let (document, revision) = match ws.editors.get_mut(&doc_id) {
        Some(slot) => match slot.language.as_mut() {
            Some(tools) => {
                let same = Arc::ptr_eq(&tools.host, &formatter.host);
                if same && tools.has_pending() {
                    send_pending(tools, doc_id, slot.state.read(cx).text().clone(), cx);
                }
                (same.then_some(tools.document), tools.diagnostics.revision())
            }
            None => (None, 0),
        },
        None => (None, 0),
    };
    let (reply, receiver) = async_channel::bounded(1);
    let request = FormatRequest {
        document,
        revision,
        params: FormatParams::new(
            formatter.tool,
            input.path,
            input.language,
            input.text.to_string(),
            input.tab_size,
            input.hard_tabs,
        ),
        deadline: input.deadline,
    };
    let command = Command::Format {
        request: Box::new(request),
        reply,
    };
    formatter.commands.try_send(command).ok().map(|()| receiver)
}

/// One choice for a language in Settings: choice id and extension name.
pub(crate) type FormatterOption = (String, Arc<str>);

/// Languages that extension formatters handle, with their formatters, for Settings.
pub(crate) fn languages(
    ws: &CresoWorkspace,
) -> BTreeMap<&'static str, (LanguageId, Vec<FormatterOption>)> {
    let mut languages: BTreeMap<&'static str, (LanguageId, Vec<FormatterOption>)> = BTreeMap::new();
    for host in &ws.extensions.language_tools.hosts {
        // Like `LanguageTools::formatting_tool`, the first tool of a package for a language
        // formats it.
        let mut covered = HashSet::new();
        for tool in host.tools.tools().iter().filter(|tool| tool.formatting) {
            let id = extension_formatter_id(host.tools.extension_id(), &tool.id);
            for language in tool.files.iter().filter_map(|file| language_of(file)) {
                if !covered.insert(language.syntax_key()) {
                    continue;
                }
                let (_, options) = languages
                    .entry(language.syntax_key())
                    .or_insert_with(|| (language, Vec::new()));
                options.push((id.clone(), Arc::clone(&host.name)));
            }
        }
    }
    languages
}

/// The language of a `[[language_tools]]` file type.
fn language_of(file: &str) -> Option<LanguageId> {
    file.strip_prefix(LANGUAGE_PREFIX).map_or_else(
        || Some(LanguageId::from_path(Path::new(&format!("file.{file}")))),
        |key| {
            ALL_LANGUAGES
                .iter()
                .copied()
                .find(|language| language.syntax_key() == key)
                .or_else(|| creso_core::language_addons::Pack::installed(key).map(LanguageId::Pack))
        },
    )
}

/// A `'static` copy of an extension name for formatter messages, which name tools with
/// `&'static str`. One copy per distinct name, so the set stays as small as the inventory.
fn static_name(name: &str) -> &'static str {
    static NAMES: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    let names = names.get_or_insert_with(HashSet::new);
    if let Some(known) = names.get(name) {
        return known;
    }
    let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.insert(leaked);
    leaked
}

#[cfg(test)]
mod tests {
    use super::{language_of, static_name};
    use creso_core::LanguageId;

    #[test]
    fn file_types_map_to_languages() {
        assert_eq!(language_of("language:rust"), Some(LanguageId::Rust));
        assert_eq!(language_of("md"), Some(LanguageId::Markdown));
        assert_eq!(language_of("language:nope"), None);
    }

    #[test]
    fn names_are_copied_once() {
        let first = static_name("Formatter");
        let second = static_name("Formatter");
        assert!(std::ptr::eq(first, second));
    }
}
