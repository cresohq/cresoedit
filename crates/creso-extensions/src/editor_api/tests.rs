use wasm_encoder::{
    BlockType, CodeSection, ConstExpr, DataSection, EntityType, ExportKind, ExportSection,
    Function, FunctionSection, HeapType, ImportSection, MemorySection, MemoryType, Module, RefType,
    TableSection, TableType, TagKind, TagSection, TagType, TypeSection, ValType,
};

use super::{CommandEffect, CommandError, CommandRequest, EditorPlugin};

/// What one test changes about a guest that otherwise replaces the selection with "Hello".
struct Guest<'a> {
    /// Adds types behind the three every guest has.
    types: &'a dyn Fn(&mut TypeSection),
    imports: ImportSection,
    memories: Vec<MemoryType>,
    tables: Vec<TableType>,
    tags: TagSection,
    /// Instructions `creso_run` executes before it returns its answer.
    run: &'a dyn Fn(&mut Function),
}

impl Default for Guest<'_> {
    fn default() -> Self {
        Self {
            types: &|_| {},
            imports: ImportSection::new(),
            memories: vec![memory(8)],
            tables: Vec::new(),
            tags: TagSection::new(),
            run: &|_| {},
        }
    }
}

const fn memory(pages: u64) -> MemoryType {
    MemoryType {
        minimum: pages,
        maximum: None,
        memory64: false,
        shared: false,
        page_size_log2: None,
    }
}

const fn table(minimum: u64, element_type: RefType) -> TableType {
    TableType {
        element_type,
        table64: false,
        minimum,
        maximum: None,
        shared: false,
    }
}

impl Guest<'_> {
    fn bytes(&self) -> Vec<u8> {
        let message = br#"{"type":"replace_selection","text":"Hello"}"#;
        let mut types = TypeSection::new();
        types.ty().function([ValType::I32], [ValType::I32]);
        types
            .ty()
            .function([ValType::I32, ValType::I32], [ValType::I64]);
        types.ty().function([], []);
        (self.types)(&mut types);
        let mut functions = FunctionSection::new();
        functions.function(0).function(1);
        let mut tables = TableSection::new();
        for table in &self.tables {
            tables.table(*table);
        }
        let mut memories = MemorySection::new();
        for memory in &self.memories {
            memories.memory(*memory);
        }
        let mut exports = ExportSection::new();
        exports.export("memory", ExportKind::Memory, 0);
        let start = self.imports.len();
        exports.export("creso_input", ExportKind::Func, start);
        exports.export("creso_run", ExportKind::Func, start + 1);
        let mut input = Function::new([]);
        input.instructions().i32_const(4096).end();
        let mut run = Function::new([]);
        (self.run)(&mut run);
        run.instructions().i64_const(43).end();
        let mut code = CodeSection::new();
        code.function(&input).function(&run);
        let mut data = DataSection::new();
        data.active(0, &ConstExpr::i32_const(0), message.iter().copied());

        let mut module = Module::new();
        module.section(&types);
        if !self.imports.is_empty() {
            module.section(&self.imports);
        }
        module
            .section(&functions)
            .section(&tables)
            .section(&memories);
        if !self.tags.is_empty() {
            module.section(&self.tags);
        }
        module.section(&exports).section(&code).section(&data);
        module.finish()
    }

    fn compile(&self) -> Result<EditorPlugin, CommandError> {
        EditorPlugin::compile(&self.bytes())
    }
}

fn run(guest: &Guest<'_>) -> Result<CommandEffect, CommandError> {
    guest.compile()?.run(&CommandRequest {
        command: "test",
        language: Some("text"),
        selection: Some("world"),
        ..CommandRequest::default()
    })
}

fn hello() -> CommandEffect {
    CommandEffect::ReplaceSelection {
        text: "Hello".into(),
    }
}

#[test]
fn loads_and_runs_a_guest() -> Result<(), CommandError> {
    assert_eq!(run(&Guest::default())?, hello());
    Ok(())
}

#[test]
fn rejects_imports() {
    let mut imports = ImportSection::new();
    imports.import("external", "access", EntityType::Function(0));
    let guest = Guest {
        imports,
        ..Guest::default()
    };
    assert!(matches!(guest.compile(), Err(CommandError::Imports)));
}

#[test]
fn stops_guests_that_never_return() -> Result<(), CommandError> {
    let endless_loop: &dyn Fn(&mut Function) = &|run| {
        run.instructions().loop_(BlockType::Empty).br(0).end();
    };
    let endless_recursion: &dyn Fn(&mut Function) = &|run| {
        run.instructions().i32_const(0).i32_const(0).call(1).drop();
    };
    for (name, body) in [("loop", endless_loop), ("recursion", endless_recursion)] {
        let guest = Guest {
            run: body,
            ..Guest::default()
        };
        // Loading works; only the command itself is stopped.
        guest.compile()?;
        assert!(
            matches!(run(&guest), Err(CommandError::Runtime(_))),
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn limits_memory_and_tables() {
    let functions = |minimum| table(minimum, RefType::FUNCREF);
    for (name, memories, tables, allowed) in [
        ("16 MiB", vec![memory(256)], vec![], true),
        ("over 16 MiB", vec![memory(257)], vec![], false),
        ("two memories", vec![memory(1), memory(1)], vec![], false),
        ("full table", vec![memory(8)], vec![functions(10_000)], true),
        ("big table", vec![memory(8)], vec![functions(10_001)], false),
        ("four tables", vec![memory(8)], vec![functions(1); 4], true),
        ("five tables", vec![memory(8)], vec![functions(1); 5], false),
    ] {
        let guest = Guest {
            memories,
            tables,
            ..Guest::default()
        };
        let result = guest.compile();
        assert_eq!(result.is_ok(), allowed, "{name}: {result:?}");
    }
}

#[test]
fn limits_memory_growth() -> Result<(), CommandError> {
    // Grows by `pages` and traps unless `memory.grow` answers `expected`.
    let grow = |pages: i32, expected: i32| {
        run(&Guest {
            run: &move |run| {
                run.instructions()
                    .i32_const(pages)
                    .memory_grow(0)
                    .i32_const(expected)
                    .i32_ne()
                    .if_(BlockType::Empty)
                    .unreachable()
                    .end();
            },
            ..Guest::default()
        })
    };
    assert_eq!(grow(248, 8)?, hello(), "8 + 248 pages are exactly 16 MiB");
    assert_eq!(grow(249, -1)?, hello(), "one page more is refused");
    Ok(())
}

/// In the app, tree-sitter's `wasm` feature builds Wasmtime with garbage collection, which allows the
/// first four unless the engine turns them off. The dev-dependency on `wasmtime` does the same here.
#[test]
fn rejects_garbage_collection_exceptions_and_threads() {
    let mut tags = TagSection::new();
    tags.tag(TagType {
        kind: TagKind::Exception,
        func_type_idx: 2,
    });
    let cases = [
        (
            "struct type",
            Guest {
                types: &|types| {
                    types.ty().struct_([]);
                },
                ..Guest::default()
            },
        ),
        (
            "host reference",
            Guest {
                tables: vec![table(1, RefType::EXTERNREF)],
                ..Guest::default()
            },
        ),
        (
            "typed function reference",
            Guest {
                tables: vec![table(
                    1,
                    RefType {
                        nullable: true,
                        heap_type: HeapType::Concrete(2),
                    },
                )],
                ..Guest::default()
            },
        ),
        (
            "exception",
            Guest {
                tags,
                ..Guest::default()
            },
        ),
        (
            "shared memory",
            Guest {
                memories: vec![MemoryType {
                    maximum: Some(8),
                    shared: true,
                    ..memory(8)
                }],
                ..Guest::default()
            },
        ),
    ];
    for (name, guest) in cases {
        assert!(
            matches!(guest.compile(), Err(CommandError::Runtime(_))),
            "{name}"
        );
    }
}

#[test]
fn shares_wasmtime_engine_across_compiled_plugins() -> Result<(), CommandError> {
    let first = Guest::default().compile()?;
    let second = Guest::default().compile()?;
    assert!(wasmtime::Engine::same(
        first.module.engine(),
        second.module.engine()
    ));
    Ok(())
}
