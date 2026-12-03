# Performance- & RAM-Findings

Stand: 2026-12-03 · Referenzdatei: `staging-pages-content-cs-…sql`
(28,7 MB, 4.473 Zeilen, 4.434 davon > 1.000 Zeichen, Median ~6,1 KB/Zeile, max. 69.187 Zeichen).

| # | Finding | Status |
|---|---|---|
| 1 | Scrollen: lange Zeilen wurden pro Frame komplett geshaped und gemalt | ✅ behoben (gpui-base-Patch) |
| 2 | Tippen: voller Text-Roundtrip pro Tastendruck (17–20 ms) | ✅ behoben |
| 3 | RAM: drei Vollkopien jeder offenen Datei | ✅ behoben (eine geteilte Kopie) |
| 4 | Status-Bar: Zeilen-Scan bei jedem Workspace-Render | ✅ behoben |
| 5 | Terminal-Scrollback (bis ~32 MB pro volle Session) | ➖ bewusst belassen |

---

## 1. Scrollen in Dateien mit sehr langen Zeilen ✅

**Problem:** Ohne Soft-Wrap wurde jede sichtbare Zeile in voller Länge geshaped
(`gpui-base` `layout_lines`) und beim Malen Glyphe für Glyphe durchlaufen. Bei dieser Datei
waren das ~400.000 Glyphen pro Frame, sichtbar davon ~1–2 %. Der Line-Layout-Cache von GPUI
hält nur zwei Frames, deshalb wurde beim schnellen Freilauf-Scrollen fast jede Zeile neu geshaped.

Gemessen (Core Text, echte Zeilen): 60 Zeilen Viewport komplett neu geshaped = **4,3 ms**,
nur die sichtbaren ~300 Spalten = **0,26 ms**. Dazu kamen GPUI-seitige Schleifen über alle
Glyphen (geschätzt 3–5 ms).

**Lösung:** gepatchtes `gpui-base` unter `vendor/gpui-base` (Details in `vendor/README.md`):
- Pro Font wird einmal geprüft, ob die Schrift monospace ist, und jedes Nicht-ASCII-Zeichen
  einmal, ob es genau eine Zelle breit ist.
- Lange Zeilen (≥ 2 KB) bekommen einen `CellIndex` (Spalte ↔ Byte ↔ x, Checkpoints alle
  64 Spalten). Er wird über Frames und Edits hinweg gecacht und nach Edits per Inhaltsvergleich
  wiederverwendet.
- Geshaped wird nur ein Fenster von ~512 Spalten um den sichtbaren Bereich, auf 256-Spalten-Bänder
  gerastert. Damit trifft vertikales Scrollen GPUIs Cache. Der Rest der Zeile ist als vermessenes,
  ungeshaptes Fragment exakt positioniert, sodass Cursor, Selektion, Klicks, Suche und Scroll-Breite
  weiter stimmen.
- Springt der Cursor aus dem Fenster (End, Suche, Klick), werden die Zeilen im selben Frame neu
  gelayoutet, es gibt also keinen Frame mit leerem Text.
- Die Breite der längsten Zeile kommt aus dem `CellIndex`, die 69-KB-Zeile wird dafür nicht
  mehr pro Edit geshaped.
- Fallback auf den alten Pfad bei: Proportional-Fonts, Soft-Wrap, Tabs, breiten, kombinierenden
  oder RTL-Zeichen und Zeilen < 2 KB.

## 2. Tippen in großen Dateien ✅

**Problem:** `sync_editor_change` kopierte pro Änderung den ganzen Text dreimal, verglich ihn
komplett und baute die Document-Rope neu auf: 17–20 ms auf dem UI-Thread bei 28,7 MB.

**Lösung:**
- `creso-core` nutzt jetzt denselben Rope-Typ wie der Editor (`ropey 2.0.0-beta.1`, exakt
  gepinnt). `Document::sync_rope` übernimmt den Editor-Rope per O(1)-Clone mit geteilten Chunks.
- Der Dirty-Status kostet O(1), sobald sich die Länge unterscheidet. Nur bei gleich langen
  Buffern wird verglichen.
- `\r`-Erkennung ohne Voll-Scan: Ein `LineFeedTracker` prüft nur den eingefügten Text jedes
  gemeldeten Edits (`InputEditsEvent`). Unklare Fälle fallen auf einen sicheren Scan zurück.
- Off-Thread-Analyse (Symbole, Gutter, Blame, URLs) bekommt den Rope und erzeugt den String
  nur, wenn mindestens eine Analyse innerhalb ihres Größenlimits liegt.

## 3. RAM: eine geteilte Kopie pro Datei ✅

**Vorher:** Document-Rope + `saved_snapshot: String` + Editor-Rope, also ≈ 3× Dateigröße
(beim Öffnen kurzzeitig ~5×).

**Jetzt:** Editor (`EditorState::default_rope`), Document und gespeicherter Stand teilen sich
einen Rope. Nach Edits werden nur die geänderten Chunks kopiert. Speichern streamt die
Rope-Chunks direkt in die Temp-Datei (`DocumentTextSnapshot::save_to`, inklusive CRLF-Encoding),
ohne den Text zweimal als String aufzubauen. Laden kopiert LF-Dateien nicht mehr unnötig.

## 4. Status-Bar ✅

Der effektive Soft-Wrap-Status wird pro Editor-Slot gecacht. Die Status-Bar scannt beim Rendern
keine Dokumentzeilen mehr.

## 5. Terminal-Scrollback ➖

5.000 Zeilen × 32 B/Zelle ≈ 32 MB bei 200 Spalten, aber nur für tatsächlich voll gelaufene
Sessions (vt100 legt Zeilen erst an, wenn sie gebraucht werden). Weniger Scrollback wäre ein
Feature-Verlust, deshalb bleibt es bewusst so.

---

## Geprüft und unauffällig
- Accessibility-Vollkopie pro Frame: betrifft den Code-Editor nicht (kein `InputAccessibility`).
- Analysen, URL-Scan, Symbole, Gutter, Blame, Completion, Color-Preview und
  Selection-Occurrences sind für große Dateien per `creso_core::large_file`-Limits begrenzt.
- Hintergrund-Loops (Git-Auto-Refresh, File-Watcher, Agent-Timer, Terminal-Frames) prüfen
  Busy-, Visibility- oder Dirty-Flags vor der Arbeit.
- Beim Scrollen reagieren die Workspace-Observer nicht (nur bei Selection-Änderungen).

## Bekannte, nicht selbst verursachte Check-Fehler
- `cargo deny`: `pin-project-lite 0.2.18` wurde auf crates.io zurückgezogen (yanked).
  Abhilfe: `cargo update -p pin-project-lite`.
