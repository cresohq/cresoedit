# Weg zu V1.0.0 — Refactor- & Qualitätsplan

Ziel: CresoEdit mit **sauberer, wartbarer Codebasis und stabilen Formaten** in `v1.0.0` bringen.
Kein Big-Bang, kein Feature-Freeze-Theater — aber nach 1.0 sollen keine Altlasten das Weiterbauen bremsen.

Rules & agent context (English): [AGENTS.md](AGENTS.md) · Changelog (English): [CHANGELOG.md](CHANGELOG.md)

**Rahmen:** Außer dem Maintainer nutzt CresoEdit noch niemand. Daraus folgt:
- **Keine Rückwärtskompatibilität nötig.** Alte Config-/Session-/Chat-/Catalog-Formate und Legacy-Migrationen dürfen vor 1.0 ersatzlos weg.
- **Neustart auf GitHub:** neues Profil/Repo, frische Git-Historie (ein sauberer Initial-Commit zu 1.0).
- **Kein Apple-Developer-Account:** Ad-hoc-Signing (`codesign --sign -`). Bei einer Gatekeeper-Meldung bestätigen Nutzer den ersten Start unter Datenschutz & Sicherheit.
- **Kein Release-Probelauf / kein Update-Test von 0.x**, da keine Bestandsinstallationen existieren.

> Die Zahlen und Schnitte hier sind **Orientierung, keine Verträge**. Wenn sich beim Arbeiten ein besserer
> Schnitt zeigt, diesen nehmen und den Plan anpassen. Fortschritt hier abhaken.

---

## Arbeitsweise

- Ein Hotspot pro PR/Commit (oder ein eng gekoppeltes Paar). `./scripts/check.sh` grün, 0 Rust-Warnungen.
- Reine Verschiebungen (Move-only) und Verhaltensänderungen **getrennt** committen — so bleiben Diffs reviewbar.
- Logik aus GPUI-Views herausziehen → reine Module + Unit-Tests. Views bleiben dünn.
- Gesunde Domain-Crates nicht flächig umschreiben; nur dort schneiden, wo es weh tut.
- Keine Coverage-Quote; gezielte Tests für neue und verschobene Logik.
- Nach jedem erledigten Block: Kennzahlen unten aktualisieren.

---

## Ist-Stand (2026-11-29, Phase 6, Workspace-Version `1.0.0`)

| Kennzahl | Wert |
| --- | --- |
| Rust-LOC gesamt (`src/`) | 62.003 |
| Dateien > 1.000 LOC | 3 (2 davon in `creso-ui`) |
| Größte Dateien | `workspace.rs` 1.731 · `workspace/sidebar.rs` 1.139 · `creso-core/layout.rs` 1.015 |
| `#[expect(...)]` | 3 Attribute |
| Tests (grob, `#[test]`) | core 79 · agents 67 · ui 88 · projects 32 · git 20 · terminal 15 · speech 11 · extensions 15 · color-picker 7 · extension-api 4 · joplin 4 |
| Fehlt für Release | Veröffentlichung der Extension-ZIPs auf `cresoedit-addons` (nach `v1.0.0`-Cutover) |
| Hart verdrahtete Repo-URLs | Owner `cresohq` (Konstante `GITHUB_OWNER` in `addons/catalog.rs`); Scripts/Workflows/READMEs angepasst. Sparkle-Feed weiter über `$GITHUB_REPOSITORY`. |

---

## Phase 0 — Leitplanken & Tooling (zuerst, klein, sofort wirksam)

Damit die Qualität während des Refactors nicht wieder wegläuft.

- [x] `rust-toolchain.toml` pinnt Rust 1.100.1 mit `rustfmt` und `clippy` für lokale Builds, CI und Release.
- [x] Die Workspace-MSRV entspricht mit `rust-version = "1.100.1"` der gepinnten Toolchain.
- [x] `cargo-deny` prüft Lizenzen, RustSec-Advisories, Duplikate und Quellen. Der Job `deny` meldet Duplikate als Warnung.
- [x] `cargo machete` 0.10.1 fand keine ungenutzten Abhängigkeiten.
- [x] `check.sh` erweitert.
  - [x] Größenwächter warnt ab 1.000 LOC und stoppt bei Dateien über 1.500 LOC ohne Allowlist-Eintrag. CI lehnt neue und erhöhte Einträge gegenüber der Basis ab.
  - [x] `cargo doc --workspace --no-deps` mit `-D warnings` prüft auch Links in der privaten Dokumentation.
  - [x] Der Audit prüft `println!`/`eprintln!` und `process::exit` auch in Build-Skripten.
- [x] Getrennte CI-Jobs für Lint, Tests und `cargo-deny` eingerichtet.

Lokal bestanden 202 Tests, vier blieben gemäß `#[ignore]` übersprungen. Der Größenwächter meldet 13 Dateien ab 1.000 LOC, `cargo-deny` meldet im Bereich `bans` 42 Warnungen wegen Abhängigkeitsduplikaten. Der Workflow wurde mit `actionlint` geprüft.

---

## Phase 1 — God-Files schneiden (`creso-ui`)

Vorbild für gute Schnitte: `workspace/{extensions,formatting,git_worktree,markdown_preview}.rs`.

### 1.1 `workspace.rs` (1.892, Ziel < 2.000 erreicht)

`CresoWorkspace` bleibt Struct + Orchestrierung; die `impl`-Blöcke wandern thematisch in `workspace/*`.
Vorgeschlagene Schnitte (aus den vorhandenen Funktionsgruppen abgeleitet):

| Modul | Status | Inhalt (Beispiele) |
| --- | --- | --- |
| `workspace/git_ops.rs` | [x] | `git_stage_*`, `git_commit_async`, `git_amend_async`, `git_merge_*`, `git_rebase_*`, `git_stash_*`, `run_git_mutation`, `run_git_remote_async`, Discover/Refresh |
| `workspace/git_selection.rs` | [x] | `handle_git_entry_click`, `select_git_range_to`, `collect_git_selection`, `on_git_*_selected`, Kontextmenü; pure `ordered_git_keys` / `select_git_key_range` + Tests |
| `workspace/git_diff.rs` | [x] | `git_open_diff_async`, Konflikt-Auflösung (`ours`/`theirs`/`resolved`), Hunk-Apply, Gutter-Refresh |
| `workspace/git_profiles.rs` | [x] | `apply/add/remove_git_profile`, Profil-Picker, Commit-Message-Generierung |
| `workspace/session.rs` | [ ] | Window-Session Snapshot/Sync/Restore, `save_active_project_session`, Close-Vorbereitung |
| `workspace/project.rs` | [x] | `open_project_*`, `refresh_active_project`, Watcher + Session-Persist |
| `workspace/documents.rs` | [x] | Open/Save/Save-As/Persist, Close-Tab-Flows, Preview-/Pane-Tab-Logik, Image-View-Mode |
| `workspace/editor_ops.rs` | [ ] | Zeilen verschieben/duplizieren, Soft-Wrap, Line-Ending, Sprache, Completion-Dismiss |
| `workspace/sidebar.rs` | [x] | Sidebar-Klicks, Selektion, Drag&Drop, Undo/Redo-History, Copy/Paste/Rename/Delete, Explorer-Prompt; pure `select_sidebar_path_range` + Tests |
| `workspace/panes.rs` | [x] | Vorerst in `workspace/documents.rs` mitgezogen: Split, Fokus, Tab-Drop, Preview-Tabs |
| `workspace/settings.rs` | [ ] | Settings-Modal-Wiring, Shortcuts, Toggles, UI-Scale/Zoom, Config live anwenden |
| `workspace/search.rs` | [x] | Projekt-Suche + Such-Inputs (`Cmd+Shift+F`), include/exclude/gitignore/case-sensitive |
| `workspace/image_viewer.rs` | [ ] | Image-View-Mode, Zoom |
| `workspace/actions.rs` | [ ] | Alle `on_*`-Action-Handler + `attach_*_actions` |
| `workspace/modals.rs` | [x] | Quick Open, externe Drops, File-/Folder-Dialoge, Modal-Selektion |
| `workspace/render.rs` | [x] | Status-Bar, Welcome-Screen, Center-Column, Dock-Resizer, Toasts, Banner, Action-Attach |

Reihenfolge-Empfehlung: Git-Gruppen (done) → Sidebar (done) → Render (done) → Rest.
Pure Logik, die dabei auffällt (Range-Selektion, Sidebar-History, Pfad-Rebinding nach Rename, Session-Snapshots), in testbare Funktionen ziehen.

### 1.2 `agent_panel/mod.rs` (282 Zeilen, Ziel < 1.200 erreicht)

- [x] `agent_panel/state.rs` — GPUI-freier Sitzungszustand und eigene Tests für Zustandsübergänge.
- [x] `agent_panel/events.rs` — Reines Hub-Event-Mapping mit Unit-Tests. `events/ui.rs` führt die resultierenden Seiteneffekte aus.
- [x] `agent_panel/input.rs` — Composer, Warteschlange, Zwischenablage und Kontextanhänge. Slash- und Mention-Eingaben werden wie bisher als Prompt-Text weitergegeben.
- [x] `agent_panel/view.rs` — Vollbildansicht, Panel-Chrome und Scrollzustand. `dock.rs` rendert den Dock.
- [x] `sessions.rs`, `profiles.rs`, `cli.rs` und `speech.rs` übernehmen Session-Lebenszyklus, Accounts, CLI-Aufgaben und Spracheingabe.
- [x] Die vier Lint-Ausnahmen aus der ursprünglichen `mod.rs` sind entfallen. Der Plan-Ablauf nutzt ein Enum, die CLI-Anzeige hat ihren eigenen Zustand.

### 1.3 Weitere UI-Hotspots

| Datei | Status | Stand |
| --- | --- | --- |
| `agent_panel/conversation.rs` | [x] | 2.354 → 432 LOC. Eigene Module für Nachrichten, Markdown, Tool-Aufrufe, Pläne und Composer. Unit-Tests für Plan-, Tool- und Warteschlangenformatierung. |
| `settings_modal.rs` | [x] | 2.300 → 587 LOC. Eigene Module für die Settings-Kategorien und gemeinsame Controls. Die Shortcut-Liste zeigt Konflikte zwischen konfigurierbaren Belegungen mit überlappendem Geltungsbereich. |
| `git_panel.rs` | [x] | 1.582 → 208 LOC. Änderungen, Commit-Box, Branch/Sync-Header, Verlauf und Diff-Ansicht sind eigene Module. Vier `#[expect]`-Attribute entfernt. |
| `split_view.rs`, `terminal_panel.rs` | [x] | 295 bzw. 505 LOC. Pane- und Terminal-Rendering ausgelagert. Tests für Split-Geometrie, Terminalraster und PTY-Tastenfolgen. |
| `color_preview.rs`, `app_state.rs`, `actions.rs`, `sidebar.rs`, `modals.rs` (800–930) | Bei Feature-Arbeit | Betroffene Logik dann in Untermodule ziehen. |

### 1.4 Große Dateien in Library-Crates

Weniger dringend (Logik ist bereits UI-frei), aber vor 1.0 sinnvoll:

- [x] `creso-agents/protocol/acp.rs` (1.747 → 9 LOC) und `protocol/codex.rs` (1.124 → 11 LOC). Eigene Module für Transport, Nachrichten-Mapping und Sitzungen. JSON-Fixtures aus der Protokolldokumentation prüfen Werkzeugereignisse, Berechtigungsoptionen und Quota-Daten.
- [x] `creso-agents/model.rs` (1.253 → 19 LOC). Eigene Module für Nachrichten, Tool-Aufrufe, Sitzungen, Einstellungen, Provider, Pläne und Verbrauchsdaten. Getestete Zahlenkonvertierungen ersetzen die vier Cast-`expect`-Attribute.
- [x] `creso-git/client.rs` (1.396 → 146 LOC). Status, Branches, Sync, Merge, Stash, Commits und Worktree-Operationen liegen in Untermodulen.
- [x] `creso-projects/tree.rs` (1.047 → 803 LOC). Der Scanner und seine Tests liegen in `tree/index.rs`. Der Schnitt begleitet die Änderungen am `.gitignore`-Verhalten.
- Bei Änderungen an `creso-core/layout.rs` (1.015 LOC) das Modul gezielt aufteilen.

---

## Phase 2 — Test-Lücken schließen

Fokus: Pfade, bei denen ein Bug **Daten kostet** oder **Vertrauen kostet**.

### 2.1 Datenverlust-kritisch (V1-Blocker)

- [x] `creso-git` prüft Checkout, Merge und Sync bei lokalen Änderungen, falschem Branch und Konflikten. Integrationstests mit echten temporären Git-Repos decken außerdem gezieltes Discard, veraltete Hunks und konflikthaftes Stash-Pop ab.
- [x] `creso-core` prüft Save/Reload, LF und CRLF, UTF-8-Randfälle und den Dirty-Status bei Undo-/Redo-Textständen. Asynchrone Saves erfassen die tatsächlich geschriebene Revision und ihre Zeilenenden.
- [x] Git-Operationen und Discard berücksichtigen offene Dokumente in allen Fenstern. Getestete Logik schützt unsichere Buffer vor Reload und Überschreiben.
- [x] Unlesbare oder unbekannte Session-Dateien führen zu einem leeren Restore. Der nächste Save bewahrt ihre Originalbytes in einer eindeutigen `session-recovery-*.toml`-Datei auf.

### 2.2 Ungetestete Library-Module

- [x] `creso-agents/protocol/jsonrpc.rs` — Framing, Request/Response-Korrelation, Fehler- und Teilnachrichten.
- [x] `creso-agents/rewind.rs`, `hub`, `cli_manager` — Rewind-Grenzen, Sitzungsende, fehlende CLIs und Versionsabweichungen.
- [x] `creso-core/theme.rs` — Parsing der Erscheinung und ANSI-Farben, Standard-Themes und Fallbacks bei ungültigen Vorschaufarben.
- [x] `creso-extensions/addons.rs` — Katalog- und Paketvalidierung, manipulierte Nutzdaten sowie fehlende, fehlerhafte oder mit einem anderen Schlüssel erstellte Signaturen.
- [ ] Ablauf von Katalogsignaturen. Das aktuelle Ed25519-Katalogformat enthält keine Gültigkeitsdauer. Die Formatentscheidung gehört zu Phase 5.
- [x] `creso-extension-api` — JSON-Vertrag und Round-Trips für Dokument- und Farbanbieter.
- [x] `extensions/joplin` — Parsing und Mapping von Notizbüchern, Notizseiten, Dokumenten und Verfügbarkeitsstatus.

### 2.3 Property-Tests, wo sie sich lohnen

`proptest` ist in `core` und `agents` schon da. Kandidaten: `line_ops`, `layout`, Git-`parser`, Fuzzy-Suche (`projects`), Terminal-Snapshot, Color-Literal-Parser.

### 2.4 `creso-ui`

Nur pure Hilfslogik testen (Filter, Sortierung, Pfad-/Titel-Helfer, State-Übergänge, Shortcut-Konflikte). Keine Widget-Baum-Tests als V1-Blocker.
Faustregel: Jeder Schnitt aus Phase 1 bringt die Tests für die dabei herausgezogene Logik mit.

---

## Phase 3 — Lint-Schulden abbauen

`#[expect]` ist erlaubt, soll aber **die Ausnahme mit gutem Grund** sein, nicht die Bequemlichkeit.

- [x] Renderer für Workspace, Diktat, CLI-Updates und Git-Profile aufgeteilt. Quick Open, Hex-Formatierung und ACP-Dispatch verwenden zusammengehörige Parameter und Zustände.
- [x] VT100-Textattribute und Hex-Formatoptionen in eigenen Typen gebündelt. Die zwei Config-Ausnahmen dokumentieren die unabhängigen Boolean-Schlüssel im bestehenden TOML-Format.
- [x] Geprüfte Zahlenkonvertierungen für Farbkanäle, Terminalraster, Scrollen und Codex-Quota. Unit-Tests prüfen Rundung, Sättigung und nicht endliche Eingaben, wo der jeweilige Datentyp sie zulässt.
- [x] `unused_self` im Farbdialog entfernt. Für den Rewind dokumentiert `future_not_send` die Bindung an den GPUI-Fensterthread. Es gibt keine `indexing_slicing`-Ausnahme.
- Ziel: **≤ 10 `expect`s** im Workspace, jede mit konkreter `reason`.
- Nicht: Expects löschen und Lints global lockern.

Stand nach Phase 3: drei begründete `#[expect]`-Attribute im Workspace.

---

## Phase 4 — Robustheit & Betrieb

- [x] **Panic-Hook + Crash-Log**: Panic schreibt nach `…/cresoedit/logs/crash-pending.log`; beim nächsten Start Hinweis in der Statusleiste, Archiv als `last-crash.log`.
- [x] **Datei-Logging**: `tracing` → stderr + daily rolling `cresoedit.log.*`; Level via Settings (`log_level`) und `CRESO_LOG` / `RUST_LOG` (Env gewinnt; Settings gelten nach Restart).
- [x] **UI-Thread-Audit**: User-Themes laden nur noch über den Background-Watcher; Icon-Packs, Restore-`is_file`/`is_dir`-Filter und Project-Tab-Existenzchecks laufen auf dem Background-Executor. Settings-`create_dir` und Git-Konflikt-Reads waren bereits off-thread.
- [x] **Fehler sichtbar machen**: `user_error::ErrorDomain` + `CresoWorkspace::report_error` für Git/Agents/Extensions/Terminal/Project; Statusleiste statt stiller Logs.
- [x] **Performance-Budgets** (gemessen 2026-11-29, Debug, dieses Repo; Re-Check vor Release mit `cargo test -p creso-projects --test perf_smoke -- --ignored --nocapture`):

  | Szene | Budget | Messung |
  | --- | --- | --- |
  | Tree-Index (~2k Dateien, gitignore) | ≤ 8 s | ~81 ms |
  | Projekt-Suche (`fn scan_project_tree`) | ≤ 10 s | ~104 ms |
  | Große Datei lesen (50 MB / ~1M Zeilen) | ≤ 5 s | ~73 ms |
  | Git-Status (CLI-Proxy dieses Repos) | ≤ 2 s | ~29 ms |
  | Kaltstart bis erstes Fenster (Release, Apple Silicon) | ≤ 2.5 s | manuell vor Release |

- [x] **Ressourcen**: `shutdown_runtime_resources` beendet Agents, Project-Watcher und PTY-Tabs beim Fenster-Close und App-Quit (`Drop` der Sessions killt Shell-/Agent-Kinder).

---

## Phase 5 — Altlasten weg, Formate für 1.0 festziehen

Da es keine Bestandsnutzer gibt, ist **jetzt** der billigste Zeitpunkt, Formate sauber zu machen. Ab 1.0 gilt dann SemVer.

- [x] **Legacy-Migrationspfade entfernen** (Config-Altfelder, Chat-Titel-Migration, `catalog.json`-Fallback, `languages-v3`-Legacy im Extension-Release, alte Session-Formate). Ersatzlos löschen, Tests mit aufräumen.
- [x] **Config**: Felder aufräumen/umbenennen, solange es nichts kostet. Mit `schema_version = 1` starten, damit spätere Migrationen möglich sind (Migrations-Kette erst bauen, wenn nach 1.0 der erste Breaking-Change kommt). Kaputte Config → Backup + Defaults statt Absturz.
- [x] **Session-, Chat-Store-, Profile-Formate**: ebenso bereinigen und mit Version 1 versehen.
- [x] **Keybinding-/Action-Namen** final festlegen (werden in Nutzer-Configs referenziert).
- [x] **`creso-extension-api`**: Oberfläche reviewen, `#![warn(missing_docs)]`, Kompatibilitätsregel für Extensions kurz dokumentieren.
- [x] **Extension-Catalog-/Addon-Format**: nur noch `catalog-v2` (bzw. als `v1` neu starten), Schema kurz dokumentieren.
- [x] **`pub`-Audit** in Library-Crates: nur exportieren, was gebraucht wird (`pub(crate)` bevorzugen).

---

## Phase 6 — Neustart-Repo & `v1.0.0`

### 6.1 Repo-Neustart vorbereiten (vor dem Initial-Commit)

- [x] **Repo-URLs zentralisieren**: Owner `cresohq` — im Code als `GITHUB_OWNER` in `addons/catalog.rs`; Scripts/Workflows/READMEs spiegeln denselben Wert. Keine `bwfront`-Referenzen mehr im Produktcode.
- [x] **Secrets & Privates prüfen**: `gitleaks detect --no-git` (ohne `target/`); persönliche Test-Pfade (`/Users/bcode/...`) auf neutrale Fixtures umgestellt. Vor dem Initial-Commit erneut scannen.
- [x] `.gitignore` prüfen (`target/`, `dist/`, `.env*`, `*.pem`, Sparkle-private-key, `*.dmg`/`appcast.xml`).
- [x] **Signier-Keys neu erzeugen**: Sparkle-EdDSA unter Keychain-Account `cresohq` (`SUPublicEDKey` `tafDv9…egc=`); Extension-Catalog Ed25519 neu, Public Key in `catalog-key.txt` / `CRESO_ADDON_PUBLIC_KEY`. Private Keys nur lokal (`~/.config/cresoedit/signing-keys/`, Keychain) und als GitHub-Secrets.
- [x] `cresoedit-addons` unter `cresohq` angelegt; leerer signierter `catalog-v2.json` auf Branch `addon-catalog` veröffentlicht. Extension-ZIPs folgen, sobald Quellcode auf `cresohq/cresoedit` liegt (Phase 6.3) und Publish Extension läuft.
- [x] GitHub-Actions-Variablen/Secrets gesetzt: `cresohq/cresoedit` → `SPARKLE_PUBLIC_KEY`, `SPARKLE_PRIVATE_KEY`, `CRESO_ADDON_PUBLIC_KEY`; `cresohq/cresoedit-addons` → `CRESO_ADDON_PUBLIC_KEY`, `CRESO_ADDON_PRIVATE_KEY`.

### 6.2 Release ohne Apple-Developer-Account

- [x] Workflows/Skripte von allem befreien, was Developer-ID oder Notarisierung voraussetzt; **Ad-hoc-Signing** (`codesign --sign -`) bleibt. (War bereits der Fall; dokumentiert in `bundle-macos.sh` / `build-sparkle.sh` / `release.yml`, Nested Helper wird vor dem Outer Bundle ad-hoc signiert.)
- [x] README: Installationshinweis für Gatekeeper (Datenschutz & Sicherheit → Dennoch öffnen).
- [x] Sparkle-Auto-Update behalten (funktioniert über EdDSA, unabhängig von Apple). Ob ein Update auf der ad-hoc signierten App sauber durchläuft, beim ersten echten `1.0.1` prüfen — kein Gate für 1.0.

### 6.3 Inhalt & Schnitt

- [x] `LICENSE` (MIT, wie in `Cargo.toml` deklariert) ins Repo.
- [x] Third-Party-Notices mit `cargo-about` generieren und im App-Bundle mitliefern.
- [x] `README.md` auf 1.0-Stand: Installation, Systemanforderungen, Agent-CLIs, Extensions, bekannte Einschränkungen.
- [x] Version `0.2.0` → `1.0.0` (Workspace + Bundle-Metadaten).
- [x] `CHANGELOG.md` mit einem Eintrag `1.0.0` anlegen und ab da kurz pflegen.
- [x] Kurze persönliche Smoke-Runde vor dem Tag: Projekt öffnen, editieren, speichern, Split, Suche, Git-Flow (stage/commit/push/pull/merge/Konflikt), Terminal, Agent-Chat, Extension installieren, Settings.
- [x] Neues Repo: ein Initial-Commit, Tag `v1.0.0`, Release-Workflow baut das Apple-Silicon-ZIP. Altes Repo archivieren oder privat stellen.
- [x] `AGENTS.md`/Docs auf `cresohq` ausrichten; Qualitätsregeln §1–§5 liegen direkt in `AGENTS.md` (Englisch; kein separates `.gemini/rules`). `CHANGELOG.md` ebenfalls Englisch.

---

## Nicht-Ziele vor V1.0

- Neuarchitektur der Crate-Grenzen (stimmen weitgehend).
- UI-End-to-End-/Screenshot-Suite als Release-Gate.
- Prozentuale Coverage-Vorgabe.
- Massen-Renames oder reine Format-PRs.
- Plattform-Ausbau (Linux/Windows) — 1.0 ist macOS.
- Rückwärtskompatibilität zu 0.x (Formate, Configs, Update-Pfad).
- Apple Developer ID, Notarisierung, App-Store.
- Release-Probeläufe / RC-Tags.

---

## Release-Gate: „bereit für `v1.0.0`“

Orientierungswerte — lieber ehrlich abweichen und begründen als schönrechnen.

- [x] Keine Datei in `crates/*/src` > 2.000 LOC; `workspace.rs` < 2.000 (1.731), `agent_panel/mod.rs` < 1.200 (282).
- [x] Datei-Größen-Wächter in `check.sh` aktiv; CI prüft, dass die Allowlist nur schrumpft.
- [x] ≤ 10 `#[expect]`, alle mit konkreter Begründung (Stand: 3).
- [x] Datenverlust-kritische Pfade (Phase 2.1) mit Tests abgedeckt; keine Lib-Datei > 250 LOC ohne Tests.
- [x] `cargo-deny` grün in CI (0 Errors; Duplikate bewusst `warn`), Toolchain `1.100.1` gepinnt.
- [x] Panic-Hook/Crash-Log und Datei-Logging aktiv.
- [x] Legacy-Migrationen entfernt, persistente Formate bereinigt und mit Version 1 versehen.
- [x] Keine `bwfront`-Referenzen mehr, Secret-Scan sauber, neue Signier-Keys aktiv (Phase 6.1).
- [x] `LICENSE`, Notices, `CHANGELOG.md`, aktualisierte Doku vorhanden.
- [x] Smoke-Runde durchlaufen, `./scripts/check.sh` grün.
- [x] Qualitätsregeln §1–§5 werden bei neuer Arbeit eingehalten (keine Regression in alte Muster).
