//! Versioned editor command ABI for WebAssembly add-ons.

use std::sync::OnceLock;

pub use creso_extension_api::extension::Target;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use wasmtime::{Config, Engine, Instance, Module, Store, StoreLimits, StoreLimitsBuilder};

/// Version of the command API understood by this host.
pub(crate) const VERSION: u32 = 1;

const MAX_REQUEST: usize = 256 * 1024;
const MAX_RESPONSE: usize = 256 * 1024;
const MAX_MEMORY: usize = 16 * 1024 * 1024;
const FUEL: u64 = 5_000_000;

/// The editor context provided when a user invokes a contributed command.
#[derive(Debug, Serialize)]
pub struct CommandRequest<'a> {
    /// Manifest command ID.
    pub command: &'a str,
    /// Active document's language, when the add-on can read the selection.
    pub language: Option<&'a str>,
    /// Active selection. An empty selection represents the insertion point.
    pub selection: Option<&'a str>,
    /// The Explorer item or tab the command was chosen from.
    pub target: Option<Target>,
    /// Id of the clicked decoration item that ran the command.
    pub item: Option<String>,
}

/// A command's requested effect. The editor validates and applies it.
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CommandEffect {
    /// Finish without changing the editor.
    None,
    /// Display a message in the editor's status area.
    Message {
        /// Text shown to the user.
        text: String,
    },
    /// Replace the selection captured when the user invoked the command.
    ReplaceSelection {
        /// Replacement text.
        text: String,
    },
}

/// An editor command failed to load or execute.
#[derive(Debug, Error)]
pub enum CommandError {
    /// Wasmtime rejected the module, its exports or its execution.
    #[error("WebAssembly add-on failed: {0}")]
    Runtime(String),
    /// The module imports a capability this API does not provide.
    #[error("Editor add-ons cannot import host or system functions in API v1")]
    Imports,
    /// Input or output exceeded the editor API limit.
    #[error("Add-on command data exceeds the allowed size")]
    Size,
    /// The command sent or returned invalid JSON.
    #[error("Invalid add-on command data: {0}")]
    Json(#[from] serde_json::Error),
}

/// Compiled WebAssembly module for an installed editor add-on.
#[derive(Debug, Clone)]
pub struct EditorPlugin {
    module: Module,
}

impl EditorPlugin {
    /// Compiles a module and checks its command exports. Run in the background.
    ///
    /// # Errors
    /// Returns an error for an invalid module, imports or an incompatible ABI.
    pub fn compile(bytes: &[u8]) -> Result<Self, CommandError> {
        let engine = shared_engine()?;
        let module = Module::new(engine, bytes).map_err(runtime_error)?;
        if module.imports().next().is_some() {
            return Err(CommandError::Imports);
        }
        let plugin = Self { module };
        let (mut store, instance) = plugin.instantiate()?;
        instance
            .get_memory(&mut store, "memory")
            .ok_or_else(|| CommandError::Runtime("missing memory export".into()))?;
        instance
            .get_typed_func::<u32, u32>(&mut store, "creso_input")
            .map_err(runtime_error)?;
        instance
            .get_typed_func::<(u32, u32), u64>(&mut store, "creso_run")
            .map_err(runtime_error)?;
        Ok(plugin)
    }

    /// Invokes one command in a new sandbox instance. Run in the background.
    ///
    /// # Errors
    /// Returns an error if the module traps, runs out of fuel or returns invalid output.
    pub fn run(&self, request: &CommandRequest<'_>) -> Result<CommandEffect, CommandError> {
        let input = serde_json::to_vec(request)?;
        if input.len() > MAX_REQUEST {
            return Err(CommandError::Size);
        }
        let input_size = u32::try_from(input.len()).map_err(|_| CommandError::Size)?;
        let (mut store, instance) = self.instantiate()?;
        let memory = instance
            .get_memory(&mut store, "memory")
            .ok_or_else(|| CommandError::Runtime("missing memory export".into()))?;
        let pointer = instance
            .get_typed_func::<u32, u32>(&mut store, "creso_input")
            .map_err(runtime_error)?
            .call(&mut store, input_size)
            .map_err(runtime_error)?;
        memory
            .write(&mut store, pointer as usize, &input)
            .map_err(runtime_error)?;
        let response = instance
            .get_typed_func::<(u32, u32), u64>(&mut store, "creso_run")
            .map_err(runtime_error)?
            .call(&mut store, (pointer, input_size))
            .map_err(runtime_error)?;
        let offset = usize::try_from(response >> 32).map_err(|_| CommandError::Size)?;
        let size =
            usize::try_from(response & u64::from(u32::MAX)).map_err(|_| CommandError::Size)?;
        if size > MAX_RESPONSE {
            return Err(CommandError::Size);
        }
        let end = offset.checked_add(size).ok_or(CommandError::Size)?;
        let output = memory
            .data(&store)
            .get(offset..end)
            .ok_or(CommandError::Size)?;
        Ok(serde_json::from_slice(output)?)
    }

    fn instantiate(&self) -> Result<(Store<StoreLimits>, Instance), CommandError> {
        let limits = StoreLimitsBuilder::new()
            .memory_size(MAX_MEMORY)
            .table_elements(10_000)
            .memories(1)
            .tables(4)
            .instances(1)
            .build();
        let mut store = Store::new(self.module.engine(), limits);
        store.limiter(|limits| limits);
        store.set_fuel(FUEL).map_err(runtime_error)?;
        let instance = Instance::new(&mut store, &self.module, &[]).map_err(runtime_error)?;
        Ok((store, instance))
    }
}

fn shared_engine() -> Result<&'static Engine, CommandError> {
    static ENGINE: OnceLock<Result<Engine, String>> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            let mut config = Config::new();
            config.consume_fuel(true);
            Engine::new(&config).map_err(|err| err.to_string())
        })
        .as_ref()
        .map_err(|err| CommandError::Runtime(err.clone()))
}

fn runtime_error(error: impl std::fmt::Display) -> CommandError {
    CommandError::Runtime(error.to_string())
}

#[cfg(test)]
mod tests {
    use wasm_encoder::{
        BlockType, CodeSection, ConstExpr, DataSection, EntityType, ExportKind, ExportSection,
        Function, FunctionSection, ImportSection, MemorySection, MemoryType, Module, TypeSection,
        ValType,
    };

    use super::{CommandEffect, CommandError, CommandRequest, EditorPlugin};

    fn plugin_bytes(import: bool, spin: bool) -> Vec<u8> {
        let message = br#"{"type":"replace_selection","text":"Hello"}"#;
        let mut module = Module::new();
        let mut types = TypeSection::new();
        types.ty().function([ValType::I32], [ValType::I32]);
        types
            .ty()
            .function([ValType::I32, ValType::I32], [ValType::I64]);
        module.section(&types);
        if import {
            let mut imports = ImportSection::new();
            imports.import("external", "access", EntityType::Function(0));
            module.section(&imports);
        }
        let mut functions = FunctionSection::new();
        functions.function(0).function(1);
        let mut memories = MemorySection::new();
        memories.memory(MemoryType {
            minimum: 8,
            maximum: Some(8),
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        let mut exports = ExportSection::new();
        exports.export("memory", ExportKind::Memory, 0);
        let start = u32::from(import);
        exports.export("creso_input", ExportKind::Func, start);
        exports.export("creso_run", ExportKind::Func, start + 1);
        let mut input = Function::new([]);
        input.instructions().i32_const(4096).end();
        let mut run = Function::new([]);
        if spin {
            run.instructions().loop_(BlockType::Empty).br(0).end();
        }
        run.instructions().i64_const(43).end();
        let mut code = CodeSection::new();
        code.function(&input).function(&run);
        let mut data = DataSection::new();
        data.active(0, &ConstExpr::i32_const(0), message.iter().copied());
        module
            .section(&functions)
            .section(&memories)
            .section(&exports)
            .section(&code)
            .section(&data);
        module.finish()
    }

    #[test]
    fn loads_and_runs_a_guest() -> Result<(), CommandError> {
        let plugin = EditorPlugin::compile(&plugin_bytes(false, false))?;
        assert_eq!(
            plugin.run(&CommandRequest {
                command: "test",
                language: Some("text"),
                selection: Some("world"),
                target: None,
                item: None,
            })?,
            CommandEffect::ReplaceSelection {
                text: "Hello".into()
            },
        );
        assert!(matches!(
            EditorPlugin::compile(&plugin_bytes(true, false)),
            Err(CommandError::Imports)
        ));
        let infinite_loop = EditorPlugin::compile(&plugin_bytes(false, true))?;
        assert!(matches!(
            infinite_loop.run(&CommandRequest {
                command: "test",
                language: None,
                selection: None,
                target: None,
                item: None,
            }),
            Err(CommandError::Runtime(_))
        ));
        Ok(())
    }

    #[test]
    fn shares_wasmtime_engine_across_compiled_plugins() -> Result<(), CommandError> {
        let first = EditorPlugin::compile(&plugin_bytes(false, false))?;
        let second = EditorPlugin::compile(&plugin_bytes(false, false))?;
        assert!(wasmtime::Engine::same(
            first.module.engine(),
            second.module.engine()
        ));
        Ok(())
    }
}
