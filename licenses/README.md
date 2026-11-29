# Third-party notices

The macOS bundle contains the generated Cargo dependency notices and these
additional license texts. Check the upstream notices when updating the
corresponding dependencies.

- `Lucide.txt` comes from `LICENSE-LUCIDE` in the published `gpui-kit-assets`
  0.11.0 crate. It covers the bundled Lucide and Feather icons.
- `whisper.cpp.txt` comes from `whisper.cpp/LICENSE` in the published
  `whisper-rs-sys` 0.15.0 crate. It covers the vendored native implementation.

The bundle script also copies the notices shipped with the VS Code icon pack
and the Codicons. The Sparkle build supplies its license from the pinned
upstream checkout when the updater is included.
