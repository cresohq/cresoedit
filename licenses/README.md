# Third-party notices

The macOS bundle and the Linux packages contain the generated Cargo dependency
notices and these additional license texts. Check the upstream notices when
updating the corresponding dependencies.

- `Lucide.txt` comes from `LICENSE-LUCIDE` in the published `gpui-kit-assets`
  0.12.0 crate. It covers the bundled Lucide and Feather icons.
- `espeak-ng.txt` covers espeak-ng, speechPlayer and ucd-tools, which
  `espeak-rs-sys` 0.2.0 compiles from its bundled sources and links into the
  binary for Piper voices. They are GPL-3.0-or-later, although the crate
  declares MIT; `deny.toml` and `about.toml` clarify that.
- `onnxruntime.txt` holds `LICENSE` and `ThirdPartyNotices.txt` of Microsoft
  ONNX Runtime 1.24.2. `ort-sys` 2.0.0-rc.12 downloads this prebuilt library
  and links it statically for Piper voices; `cargo about` only covers the
  `ort` crates themselves. Take both files from the matching upstream tag when
  `ort` moves to another ONNX Runtime version (`build/download/dist.txt` in
  the `ort-sys` crate names it).
- `whisper.cpp.txt` comes from `whisper.cpp/LICENSE` in the published
  `whisper-rs-sys` 0.15.0 crate. It covers the vendored native implementation.

The bundle script also copies the notices shipped with the VS Code icon pack
and the Codicons. The Sparkle build supplies its license from the pinned
upstream checkout when the updater is included.

The Linux AppImage and `.tar.gz` bring their own copies of
`libxkbcommon.so.0`, `libxkbcommon-x11.so.0` and `libxcb-xkb.so.1`, taken from
the build machine. Their license texts are in `packaging/linux/licenses/`:
`libxkbcommon.txt` is `LICENSE` of libxkbcommon 1.13.2 and `libxcb.txt` is
`COPYING` of libxcb 1.17.0. The AppImage also gets the `LICENSE` file of the
AppImage runtime, which `scripts/package-linux.sh` downloads for the pinned
runtime version.

## License decision

CresoEdit is licensed under GPL-3.0-or-later since 2026-12-06 (before: MIT).
The reason is espeak-ng: it is GPL-3.0-or-later and linked into the binary, so
every distributed build has to meet the GPL. All other dependencies use
licenses that are compatible with the GPL-3.0 (see the `allow` list in
`deny.toml`). The source code of every release is the tagged commit on GitHub.

Before adding a dependency, check that its license is GPL-3.0 compatible.
`cargo deny check licenses` enforces the list.
