//! A standalone editor add-on written using Rust's WebAssembly encoder.

use std::fs::File;
use std::io::{Error, Write as _};
use std::path::PathBuf;

use wasm_encoder::{
    CodeSection, ConstExpr, DataSection, ExportKind, ExportSection, Function, FunctionSection,
    MemorySection, MemoryType, Module, TypeSection, ValType,
};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const MANIFEST: &str = r#"
id = "example.greeting"
name = "Greeting"
description = "Inserts a greeting or replaces the current selection."
version = "1.0.0"
api_version = 1
kind = "editor"
editor_access = "edit-selection"

[[commands]]
id = "insert"
label = "Insert Greeting"
"#;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or_else(|| Error::other("Pass the path for the add-on ZIP"))?;
    let mut zip = ZipWriter::new(File::create(path)?);
    zip.start_file("extension.toml", SimpleFileOptions::default())?;
    zip.write_all(MANIFEST.as_bytes())?;
    zip.start_file("plugin.wasm", SimpleFileOptions::default())?;
    zip.write_all(&guest()?)?;
    zip.finish()?;
    Ok(())
}

fn guest() -> Result<Vec<u8>, std::num::TryFromIntError> {
    const REPLY: &[u8] = br#"{"type":"replace_selection","text":"Hello from an add-on!"}"#;
    // Store the response at offset zero. The request starts at 1024 and has up to 256 KiB.
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], [ValType::I32]);
    types
        .ty()
        .function([ValType::I32, ValType::I32], [ValType::I64]);
    let mut functions = FunctionSection::new();
    functions.function(0).function(1);
    let mut memories = MemorySection::new();
    memories.memory(MemoryType {
        minimum: 5,
        maximum: Some(5),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    let mut exports = ExportSection::new();
    exports.export("memory", ExportKind::Memory, 0);
    exports.export("creso_input", ExportKind::Func, 0);
    exports.export("creso_run", ExportKind::Func, 1);

    let mut input = Function::new([]);
    input.instructions().i32_const(1024).end();
    let mut command = Function::new([]);
    command
        .instructions()
        .i64_const(i64::try_from(REPLY.len())?)
        .end();
    let mut code = CodeSection::new();
    code.function(&input).function(&command);
    let mut data = DataSection::new();
    data.active(0, &ConstExpr::i32_const(0), REPLY.iter().copied());
    let mut module = Module::new();
    module
        .section(&types)
        .section(&functions)
        .section(&memories)
        .section(&exports)
        .section(&code)
        .section(&data);
    Ok(module.finish())
}
