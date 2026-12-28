# Reference screenshots

`scripts/reference-screenshots.py` takes pictures of the main views in a dark and a light theme and
compares two sets. Take one before a change of the UI kit and one after it: every difference is either
meant or a mistake. What a picture cannot show is in the [feature list](features.md).

```bash
cargo build --release --locked -p creso-app
python3 -I scripts/reference-screenshots.py take target/release/cresoedit /tmp/before
# … change, build again …
python3 -I scripts/reference-screenshots.py take target/release/cresoedit /tmp/after
python3 -I scripts/reference-screenshots.py compare /tmp/before /tmp/after --marked /tmp/marked
```

- `take` needs one to two minutes for all views. `--view NAME` (repeatable) and `--theme dark|light`
  take fewer, `--jobs N` changes how many desktops run at the same time.
- `compare` names every picture that differs and where. `--marked` also writes these pictures with a
  red frame around the difference. It ends with an error when something differs.
- The pictures stay out of the repository. The maintainer's reference set is in
  `.plans/benchmarks/screenshots/` of the main checkout (about 11 MB).

## What it needs

Linux on x86_64 with `sway`, `grim`, `wtype`, `dbus`, `bubblewrap`, `imagemagick`, and `git`. The first
run downloads a few official packages (language packs, Creso Tables), checks them against fixed
checksums, and keeps them in `reference-screenshots/` of the Cargo target folder.

Compare only sets of the same computer: fonts and the graphics driver change the pictures.

## Why two runs give the same pictures

- Each view starts the app anew in its own headless Sway of 1920×1080, never on your desktop.
- The app runs in a sandbox without network. It sees no home folder, no agent CLI, and a `gh` with fixed
  answers. Its settings, project, chats, and dates come from `scripts/reference-screenshots-views.py`.
- A picture is taken once nothing changed for 1.3 seconds. Of a blinking caret always the same state is
  kept.

What still changes by itself is named in the view (`changing=…`), and `compare` leaves it out:

| View | Part |
|---|---|
| `local-history` | Times of the recorded versions |
| `routine-new` | Today's weekday and day of the month in the choices |

Ages such as "6 years ago" change once a year, at the end of June.

## Adding a view

Add a `view(…)` to `VIEWS` in `scripts/reference-screenshots-views.py`: a name, the steps (keys, clicks,
text) that lead to it, and the settings or files it needs. Look at the picture, then take it twice and
compare. Prefer keys and commands to clicks, because a click has to be moved when the layout changes.
