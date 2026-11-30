# CresoEdit-Erweiterungen

## Extensions installieren

Öffne **Extensions** in der Seitenleiste. Dort kannst du Erweiterungen suchen, installieren, aktualisieren, deaktivieren und entfernen. Mit **Install ZIP…** kannst du ein selbst gebautes Paket ausprobieren. Installierte Pakete stehen auch offline zur Verfügung.

Der Color Picker ist ein eigenständige Extension und wird mit der macOS-App als ZIP geliefert. Das ZIP enthält `extension.toml` und das ausführbare Rust-Programm `plugin`. Das Programm erkennt Farbliterale und formatiert Ersatzwerte. CresoEdit zeigt die Farbfelder und den nativen Dialog an und wendet die Änderung auf die passende Dokumentrevision an. Der Befehl erscheint unter **Quick Open → `>Color Picker`**. Spracherweiterungen findest du in derselben Liste, etwa mit `type:language python` oder `.py`. `type:extension` zeigt die übrigen Erweiterungen. **Settings → Languages** öffnet die gefilterte Extensions-Ansicht.

Baue das eigenständige Paket mit `./scripts/package-color-picker.sh` und wähle das erzeugte ZIP aus `target/addons` unter **Extensions → Install Trusted Native ZIP…**. Der Color Picker läuft mit deinen Benutzerrechten. Pakete aus dem Online-Katalog werden vor der Installation gegen den signierten Katalog geprüft.

Die [versionierte Farb-API](../crates/creso-extension-api/src/color.rs) übergibt Aufträge per JSON auf der Standardeingabe. `scan` liefert RGBA-Werte und UTF-8-Bytebereiche. `format` erhält das ursprüngliche Literal und den neuen RGBA-Wert. Das Add-on liefert den formatierten Text zurück.

## Joplin installieren

Installiere **Joplin** unter **Extensions**. Das signierte Paket verwendet denselben lokalen Account und Web-Clipper-Token wie die manuell installierte Version. Öffne danach das Joplin-Symbol in der Seitenleiste.

Für die Entwicklung kannst du Joplin auch lokal installieren.

1. Öffne in CresoEdit **Extensions → Open extensions folder**. Auf macOS liegt der Ordner unter `~/Library/Application Support/cresoedit/extensions`.
2. Führe im CresoEdit-Repository `bash scripts/package-joplin-extension.sh` aus. Kopiere den erzeugten Ordner `target/extensions/creso.joplin` in den geöffneten Erweiterungsordner.
3. Klicke in CresoEdit unter **Extensions** auf **Reload extensions**. Das Joplin-Symbol erscheint neben Suche und Git.
4. Aktiviere in Joplin Desktop den Web-Clipper-Dienst. Kopiere den Autorisierungstoken aus den Web-Clipper-Einstellungen in das Joplin-Panel in CresoEdit und klicke auf **Connect**.

Wähle ein Notizbuch oder gib einen Suchbegriff ein und drücke Enter. Ein Klick auf eine Notiz öffnet ihren Text als Editor-Tab. Speichern folgt der IDE-Einstellung **Instant autosave** (sonst `⌘S`). Joplin Desktop muss dabei laufen und übernimmt die Synchronisierung. Wenn sich der Notiztext in Joplin seit dem Öffnen geändert hat, meldet CresoEdit einen Konflikt und behält deine lokalen Änderungen im Tab.

## Lokale Dokumentanbieter entwickeln

Ein Paket ist ein Verzeichnis, dessen Name mit der `id` in `extension.toml` übereinstimmt. Die Datei nennt ein ausführbares Programm innerhalb desselben Pakets. Lege nur Pakete aus Quellen ab, denen du vertraust. Ihre Programme laufen mit deinen Benutzerrechten, sobald du das Panel verwendest.

```toml
id = "example.notes"
name = "Notes"
api_version = 1
executable = "example-notes"
icon = "notebook"
search_placeholder = "Search notes…"
```

`icon` akzeptiert `puzzle` (Standard) oder `notebook`. `search_placeholder` blendet ein Suchfeld ein. Optional blendet `credential_help` ein Verbindungsformular mit dem angegebenen Hilfetext ein. CresoEdit speichert ein erfolgreich geprüftes Token im Benutzerkonfigurationsordner in einer separaten Datei mit privaten Dateirechten unter macOS und übergibt es über die Standardeingabe.

Das Programm liest pro Start eine JSON-Anfrage von `stdin`, schreibt eine JSON-Antwort nach `stdout` und beendet sich. Zum Beispiel lädt diese Anfrage die erste Seite des Panels:

```json
{"action":{"type":"list","parent":null,"query":"","page":1}}
```

```json
{"type":"list","items":[{"id":"welcome","label":"Welcome","kind":"document"}],"has_more":false}
```

- `list` liefert Ordner (`folder`) und Dokumente (`document`). `parent` enthält beim Navigieren die Ordner-ID. Die Seitennummer beginnt bei 1.
- `open` erhält eine `id` und liefert `document` mit `title`, `language` (Dateiendung wie `md`), `text` und `revision`.
- `save` erhält `id`, `text` und die zuletzt gelesene `revision`. Die Antwort `saved` enthält die neue `revision`.
- `error` enthält eine `message`. Mit `needs_credentials: true` öffnet CresoEdit das Verbindungsformular.

Das Joplin-Paket ist eine lauffähige Rust-Referenz für das [Protokoll](../crates/creso-extension-api/src/protocol.rs).


## Wasm-Extensions entwickeln

Erstelle ein ZIP mit `extension.toml` und `plugin.wasm` im Stammverzeichnis. Die Paketversion folgt SemVer. `api_version` beschreibt die dazugehörige Schnittstelle.

```toml
id = "example.greeting"
name = "Greeting"
description = "Inserts a greeting."
version = "1.0.0"
api_version = 1
kind = "editor"
editor_access = "edit-selection"

[[commands]]
id = "insert"
label = "Insert Greeting"
```

`editor_access` ist standardmäßig `none`. Mit `read-selection` erhält das Add-on die Auswahl und die Sprache des aktiven Dokuments. Mit `edit-selection` kann es zusätzlich eine Änderung an dieser Auswahl vorschlagen. Der Host verwirft die Änderung, wenn inzwischen eine neue Dokumentrevision vorliegt. Ein leerer Auswahlbereich ist ein Einfügepunkt.

### Editor-API 1

Exportiere einen linearen 32-Bit-Speicher namens `memory` und zwei Funktionen:

- `creso_input(length: i32) -> i32` reserviert Platz für die UTF-8-Anfrage und liefert deren Byte-Offset. CresoEdit schreibt die Anfrage in diesen Bereich.
- `creso_run(pointer: i32, length: i32) -> i64` verarbeitet die Anfrage. Der Rückgabewert setzt sich aus dem Antwort-Offset in den oberen 32 Bits und der Antwortlänge in den unteren 32 Bits zusammen.

Die Anfrage ist ein JSON-Objekt wie `{"command":"insert","language":"text","selection":"world"}`. `language` und `selection` sind ohne Berechtigung `null`. Mögliche Antworten sind `{"type":"none"}`, `{"type":"message","text":"Done"}` und `{"type":"replace_selection","text":"Hello"}`. Jede Befehlsausführung startet in einer frischen Wasm-Instanz. Der Host begrenzt die Ausführung auf 5 Millionen Wasm-Fuel-Einheiten und 16 MiB linearen Speicher. Das Modul darf keine Importe deklarieren.

Das [Rust-Beispiel](../crates/creso-extensions/examples/write-editor-addon.rs) erzeugt ein installierbares Paket. Führe den Befehl im Repository aus, installiere das ZIP unter **Extensions** und starte **Greeting: Insert Greeting** über Quick Open.

```sh
cargo run --locked -p creso-extensions --example write-editor-addon -- target/example.greeting.zip
```

Ein eigenes Modul paketierst du mit Python 3.11 oder neuer, zum Beispiel mit `python3 scripts/package-addon.py extension.toml dist/addon --wasm plugin.wasm`.

## Online-Katalog veröffentlichen

Das öffentliche Repository [cresoedit-addons](https://github.com/cresohq/cresoedit-addons) hostet die ZIPs und den signierten Katalog. Jede geänderte Extension erhält eine eigene Paketversion und ein eigenes GitHub Release, zum Beispiel `addon-creso.language-python-v1.0.1`. Der Katalog `catalog-v2.json` liegt auf dem Branch `addon-catalog`.

### Catalog-Schema (`catalog-v2.json`)

Die Datei ist eine Ed25519-signierte Hülle:

```json
{ "payload": "<json-string>", "signature": "<64-byte-hex>" }
```

`payload` (nach JSON-Parse) hat Schema-Version **1**:

```json
{
  "schema": 1,
  "releases": [
    {
      "manifest": { "id": "creso.language-python", "version": "1.0.1", "api_version": 1, "...": "…" },
      "sha256": "<32-byte-hex der ZIP>"
    }
  ]
}
```

CresoEdit prüft die Signatur mit dem eingebetteten öffentlichen Schlüssel und jedes ZIP anhand seiner Prüfsumme. Ältere Katalog-URLs (`catalog.json`) werden nicht mehr gelesen.

Starte im Download-Repository unter **Actions → Publish Extension** einen Build. Gib die gewünschte Extension (`color-picker`, `joplin` oder z. B. `python`), die Sprachpaketversion und den geprüften CresoEdit-Quellstand an. Der Workflow baut und veröffentlicht das Paket.

Das Download-Repository hält den PEM-Schlüssel im Actions-Secret `CRESO_ADDON_PRIVATE_KEY` und seinen 32-Byte-Public-Key als Hex in `CRESO_ADDON_PUBLIC_KEY`. Bei einer Schlüsselrotation muss der neue öffentliche Schlüssel auch in CresoEdit ausgeliefert werden.

Vorschläge für Community-Pakete können als Pull Request mit Quellcode, Manifest und Buildanleitung eingereicht werden. Bei Aufnahme in den kuratierten Katalog wird der Build dem Release-Workflow hinzugefügt. Künftige API-Versionen können weitere Beiträge wie Editor-Dekorationen, Panels, Dokumentanbieter und projektbezogene Ereignisse anbieten. Jede neue Schnittstelle legt fest, welche Daten der Host übergibt und welche Aktionen das Add-on anfordern darf.
