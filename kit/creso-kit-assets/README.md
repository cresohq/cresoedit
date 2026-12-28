# GPUI Kit Assets

The icons of [GPUI Kit](https://gpui-kit.com), exposed as `gpui_kit::assets`.
This copy holds only the icons CresoEdit shows; every other icon of Lucide
1.43.0 is deleted.

- `assets/icons/`: the SVGs. The build script makes one variant of
  `gpui_kit::assets::IconName` from each file name.
- `default-icons.txt`: the icons `Assets` embeds. They are also the variants
  of `gpui_kit::component::IconName`.
- `icon_assets!(Name, [Bookmark, Brain])`: embeds further icons in a source of
  their own. CresoEdit lists its extra icons in `crates/creso-ui/src/assets.rs`.

To show another icon, copy its SVG from Lucide 1.43.0 into `assets/icons/`, and
add it to one of the two lists.

## License

Crate code: Apache-2.0. Lucide SVGs: ISC, with the upstream Feather-derived icons
under MIT; see [LICENSE-LUCIDE](LICENSE-LUCIDE) for complete attribution.
