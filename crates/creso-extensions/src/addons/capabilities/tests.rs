use super::super::package::parse_manifest;
use super::super::{AddonError, AddonManifest};
use super::{Capability, CapabilityKind, CapabilityReport, Declared};

const BASE: &str = r#"
id = "your-name.hello"
name = "Hello"
description = "Says hello"
version = "1.0.0"
api_version = 1
kind = "extension"
platform = "linux-x86_64"

[[commands]]
id = "hello"
label = "Say Hello"
"#;

fn manifest(extra: &str) -> Result<AddonManifest, AddonError> {
    // Top-level keys must come before the first table.
    let (head, tables) = BASE.split_at(BASE.find("[[commands]]").unwrap_or(BASE.len()));
    parse_manifest(&format!("{head}{extra}\n{tables}"))
}

fn with_table(table: &str) -> Result<AddonManifest, AddonError> {
    parse_manifest(&format!("{BASE}\n[capabilities]\n{table}"))
}

fn field_of(result: Result<AddonManifest, AddonError>) -> Option<String> {
    match result {
        Err(AddonError::Field { field, .. }) => Some(field),
        _ => None,
    }
}

#[test]
fn parses_flags_reasons_and_lists() -> Result<(), AddonError> {
    let manifest = with_table(
        r#"processes = ["gh", "git"]
network = "api.github.com"
files = false
secrets = true"#,
    )?;
    let capabilities = manifest.capabilities.clone().unwrap_or_default();
    assert_eq!(
        capabilities.processes,
        Some(Declared::List(vec!["gh".into(), "git".into()]))
    );
    assert_eq!(
        capabilities.network,
        Some(Declared::Reason("api.github.com".into()))
    );
    assert_eq!(capabilities.files, Some(Declared::Flag(false)));
    let lines = manifest.capability_report().lines();
    assert_eq!(
        lines,
        [
            "Starts other programs: gh, git",
            "Uses the network: api.github.com",
            "Uses stored secrets",
        ]
    );
    Ok(())
}

#[test]
fn rejects_values_over_the_limits() {
    let long = "x".repeat(101);
    assert_eq!(
        field_of(with_table(&format!("network = \"{long}\""))).as_deref(),
        Some("capabilities.network")
    );
    assert_eq!(
        field_of(with_table("files = \"  \"")).as_deref(),
        Some("capabilities.files")
    );
    assert_eq!(
        field_of(with_table("processes = []")).as_deref(),
        Some("capabilities.processes")
    );
    let many = (0..9).map(|i| format!("\"p{i}\"")).collect::<Vec<_>>();
    assert_eq!(
        field_of(with_table(&format!("processes = [{}]", many.join(",")))).as_deref(),
        Some("capabilities.processes")
    );
    let entry = "y".repeat(65);
    assert_eq!(
        field_of(with_table(&format!("secrets = [\"{entry}\"]"))).as_deref(),
        Some("capabilities.secrets")
    );
    assert_eq!(
        field_of(with_table("network = \"a\\nb\"")).as_deref(),
        Some("capabilities.network")
    );
    assert!(with_table(&format!("network = \"{}\"", "x".repeat(100))).is_ok());
}

#[test]
fn only_native_extensions_declare_capabilities() {
    let editor = r#"
id = "your-name.words"
name = "Words"
description = ""
version = "1.0.0"
api_version = 1
kind = "editor"

[[commands]]
id = "count"
label = "Count"

[capabilities]
network = true
"#;
    assert_eq!(
        field_of(parse_manifest(editor)).as_deref(),
        Some("capabilities")
    );
}

#[test]
fn reports_undeclared_empty_and_non_native() -> Result<(), AddonError> {
    let undeclared = manifest("")?;
    assert_eq!(
        undeclared.capability_report(),
        CapabilityReport::Undeclared(Vec::new())
    );
    assert_eq!(
        undeclared.capability_report().lines(),
        ["Does not declare what else it can do."]
    );
    let none = with_table("")?;
    assert_eq!(
        none.capability_report().lines(),
        ["Declares no access beyond the opened document."]
    );
    let mut editor = none;
    editor.kind = super::super::AddonKind::Editor;
    assert_eq!(editor.capability_report(), CapabilityReport::NotNative);
    assert_eq!(editor.capability_report().lines(), Vec::<String>::new());
    Ok(())
}

#[test]
fn credentials_and_secret_settings_imply_secrets() -> Result<(), AddonError> {
    let joplin = manifest(
        "document_search = \"Search notes…\"\ncredential_help = \"Copy the token.\"\n[capabilities]\nnetwork = \"localhost\"",
    )?;
    let report = joplin.capability_report();
    assert_eq!(
        report.items().last(),
        Some(&Capability {
            kind: CapabilityKind::Secrets,
            details: vec!["the credential its document search asks for".into()],
            implied: true,
        })
    );
    assert!(
        report
            .lines()
            .iter()
            .any(|line| line.ends_with("(not declared)"))
    );

    let settings = parse_manifest(&format!(
        "{BASE}\n[[settings]]\nid = \"token\"\ntitle = \"API token\"\ntype = \"secret\"\n"
    ))?;
    assert_eq!(
        settings.capability_report().items(),
        [Capability {
            kind: CapabilityKind::Secrets,
            details: vec!["the setting “API token”".into()],
            implied: true,
        }]
    );

    let declared = manifest(
        "document_search = \"Search notes…\"\ncredential_help = \"Copy the token.\"\n[capabilities]\nsecrets = \"Joplin token\"",
    )?;
    assert_eq!(
        declared.capability_report().lines(),
        ["Uses stored secrets: Joplin token"]
    );
    Ok(())
}

#[test]
fn an_update_reports_new_kinds_and_new_entries_only() -> Result<(), AddonError> {
    let old = with_table("processes = [\"gh\"]\nnetwork = \"api.github.com\"")?;
    let same = with_table("network = \"api.github.com\"\nprocesses = [\"gh\"]")?;
    assert_eq!(same.added_capabilities(&old), []);
    let fewer = with_table("processes = [\"gh\"]")?;
    assert_eq!(fewer.added_capabilities(&old), []);

    let more =
        with_table("processes = [\"gh\", \"git\"]\nnetwork = \"api.github.com\"\nfiles = true")?;
    let added: Vec<_> = more
        .added_capabilities(&old)
        .into_iter()
        .map(|item| item.kind)
        .collect();
    assert_eq!(added, [CapabilityKind::Processes, CapabilityKind::Files]);

    // Declaring a secret that the credential already implied adds nothing.
    let implied = manifest("document_search = \"Search…\"\ncredential_help = \"Token\"")?;
    let declared = manifest(
        "document_search = \"Search…\"\ncredential_help = \"Token\"\n[capabilities]\nsecrets = \"Joplin token\"",
    )?;
    assert_eq!(declared.added_capabilities(&implied), []);

    // An extension that starts asking for a credential gains `secrets`.
    let credential = manifest(
        "document_search = \"Search…\"\ncredential_help = \"Token\"\n[capabilities]\nprocesses = [\"gh\"]\nnetwork = \"api.github.com\"",
    )?;
    let added = credential.added_capabilities(&old);
    assert_eq!(
        added.iter().map(|item| item.kind).collect::<Vec<_>>(),
        [CapabilityKind::Secrets]
    );
    Ok(())
}

#[test]
fn lists_contributions_in_plain_language() -> Result<(), AddonError> {
    use super::super::EditorAccess;

    let manifest = parse_manifest(&format!(
        "{BASE}\n[[editors]]\nid = \"table\"\ntitle = \"Table\"\nextensions = [\"csv\", \"tsv\"]\n\n[[views]]\nid = \"stars\"\nkind = \"status\"\ntitle = \"Stars\"\n"
    ))?;
    assert_eq!(
        manifest.contribution_lines(),
        [
            "Commands: Say Hello",
            "Views: Stars",
            "Editors: Table (.csv, .tsv)",
        ]
    );
    let mut editing = manifest;
    for command in &mut editing.commands {
        command.access = Some(EditorAccess::EditDocument);
    }
    let lines = editing.contribution_lines();
    assert_eq!(
        lines.first().map(String::as_str),
        Some("Commands: Say Hello (reads and edits the open file)")
    );
    Ok(())
}

#[test]
fn bundled_extensions_declare_their_capabilities() -> Result<(), AddonError> {
    let joplin = parse_manifest(include_str!(
        "../../../../../extensions/joplin/extension.toml"
    ))?;
    let lines = joplin.capability_report().lines();
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("Uses the network"))
    );
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("Uses stored secrets"))
    );
    let image = parse_manifest(include_str!(
        "../../../../../extensions/image-editor/extension.toml"
    ))?;
    assert_eq!(
        image.capability_report().lines(),
        ["Reads or writes other files: writes copies where you choose with Save As…"]
    );
    let pdf = parse_manifest(include_str!(
        "../../../../../extensions/pdf-viewer/extension.toml"
    ))?;
    assert_eq!(
        pdf.capability_report().lines(),
        image.capability_report().lines()
    );
    let stars = parse_manifest(include_str!(
        "../../../../../extensions/github-stars/extension.toml"
    ))?;
    assert!(
        stars
            .capability_report()
            .lines()
            .iter()
            .any(|line| line.starts_with("Starts other programs: gh"))
    );
    for text in [
        include_str!("../../../../../extensions/hex-editor/extension.toml"),
        include_str!("../../../../../extensions/tables/extension.toml"),
        include_str!("../../../../../extensions/color-picker/extension.toml"),
        include_str!("../../../../creso-extension-api/template/extension.toml"),
    ] {
        let manifest = parse_manifest(text)?;
        assert_eq!(
            manifest.capability_report(),
            CapabilityReport::Declared(Vec::new()),
            "{}",
            manifest.id
        );
    }
    Ok(())
}

#[test]
fn widening_a_list_to_true_counts_and_narrowing_does_not() -> Result<(), AddonError> {
    let listed = with_table("processes = [\"gh\"]")?;
    let any = with_table("processes = true")?;
    assert_eq!(any.added_capabilities(&listed).len(), 1);
    assert_eq!(listed.added_capabilities(&any), []);
    Ok(())
}

#[test]
fn trust_is_asked_again_for_native_code_dropped_declarations_and_more_access()
-> Result<(), AddonError> {
    use super::super::{AddonKind, EditorAccess};
    use super::TrustChange;

    let declared = with_table("")?;
    let undeclared = manifest("")?;
    let network = with_table("network = true")?;
    let mut sandboxed = declared.clone();
    sandboxed.kind = AddonKind::Editor;

    assert_eq!(declared.trust_change(&declared), None);
    assert_eq!(
        undeclared.trust_change(&declared),
        Some(TrustChange::StopsDeclaring)
    );
    assert_eq!(
        network.trust_change(&declared),
        Some(TrustChange::MoreCapabilities)
    );
    assert_eq!(
        declared.trust_change(&sandboxed),
        Some(TrustChange::BecomesNative)
    );
    // Commands that may do more with the open file.
    let mut reading = declared.clone();
    for command in &mut reading.commands {
        command.access = Some(EditorAccess::ReadDocument);
    }
    assert_eq!(
        reading.trust_change(&declared),
        Some(TrustChange::MoreAccess)
    );
    assert_eq!(declared.trust_change(&reading), None);
    assert_eq!(reading.trust_change(&reading), None);
    // A first declaration only narrows what an undeclared version could do.
    assert_eq!(network.added_capabilities(&undeclared), []);
    assert_eq!(network.trust_change(&undeclared), None);
    assert_eq!(sandboxed.trust_change(&network), None);
    Ok(())
}
