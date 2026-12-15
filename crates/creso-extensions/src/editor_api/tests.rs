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
            file: None,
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
            file: None,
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
