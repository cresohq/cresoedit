# creso-kit-assets

The icons of [creso-kit](../README.md), exposed as `creso_kit::assets`. Only the icons in use are here;
every other icon of Lucide 1.43.0 is deleted.

- `assets/icons/`: the SVGs. The build script makes one variant of
  `creso_kit::assets::IconName` from each file name.
- `default-icons.txt`: the icons `Assets` embeds. They are also the variants
  of `creso_kit::component::IconName`.
- `icon_assets!(Name, [Bookmark, Brain])`: embeds further icons in a source of
  their own. A program lists the icons only it shows.

To show another icon, copy its SVG from Lucide 1.43.0 into `assets/icons/`, and
add it to one of the two lists.

## License

Crate code: Apache-2.0. Lucide SVGs: ISC, with the upstream Feather-derived icons
under MIT; see [LICENSE-LUCIDE](LICENSE-LUCIDE) for complete attribution. [ORIGIN.md](../ORIGIN.md)
names the origin of the crate.
