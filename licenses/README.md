# Third-party notices

The macOS bundle and the Linux and Windows packages contain the generated
Cargo dependency notices and these additional license texts. Check the upstream notices when
updating the corresponding dependencies.

- `Lucide.txt` comes from `LICENSE-LUCIDE` in the published `gpui-kit-assets`
  0.12.0 crate. It covers the bundled Lucide and Feather icons.
- `whisper.cpp.txt` comes from `whisper.cpp/LICENSE` in the published
  `whisper-rs-sys` 0.15.0 crate. It covers the vendored native implementation and
  `cresoedit-whisper` of the Linux and Windows packages, built from the whisper.cpp commit pinned in
  `scripts/build-voice.sh`.
- `qwentts.cpp.txt` covers the voice of Live calls (`cresoedit-voice`): qwentts.cpp with
  the ggml, cpp-httplib, and yyjson sources it contains, at the commits pinned in
  `scripts/build-voice.sh`. The Windows build changes ggml with
  `scripts/cmake/voice-windows-threads.patch`.
- `vulkan-headers.txt` covers the Khronos headers compiled into the Linux and Windows builds of that
  program (Vulkan-Headers and SPIRV-Headers), at the commits pinned in the same script.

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
The extension SDK (`crates/creso-extension-api`, with its examples and the
extension template) is licensed differently, under `MIT OR Apache-2.0` since
2026-12-22, so that extension authors can choose their own license.
The phone app (`mobile/`) is under GPL-3.0-or-later with additional permissions
(GPL section 7, `mobile/LICENSE`) since 2026-12-27, because the terms of app
stores add restrictions that the GPL alone does not allow. Its notices are
separate, see "License" in `mobile/README.md`.
Dependencies must use
licenses that are compatible with the GPL-3.0 (see the `allow` list in
`deny.toml`). The source code of every release is the tagged commit on GitHub.

Before adding a dependency, check that its license is GPL-3.0 compatible.
`cargo deny check licenses` enforces the list.
