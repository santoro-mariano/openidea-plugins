# Graphite Marketplace icons

![Graphite template](icon.svg)

1. Copy [icon.svg](icon.svg) into your plugin directory. Set the top-level
   `icon` in `plugin.toml` to the copy’s relative path.
2. Keep the 128 × 128 canvas, 100 × 100 view box, gradient and first two
   rectangles unchanged. Every plugin uses the same graphite tile.
3. Replace the diamond and dot with a distinct symbol. Use soft white
   (`#f5f6ff`) and one orange accent (`#ff8752`). Use `#232633` for
   interior cutouts if needed. Aim for 5 to 9 unit strokes with round ends
   and joins. Leave about 15 units of space on each side.
4. Check readability at 22, 36 and 100 pixels. Run
   `python3 -m unittest tools.test_panels.Panels.test_marketplace_icons_share_graphite_palette`
   from the repository root. It checks every `plugins/*/plugin.toml` listing
   for the shared tile, symbol colors and duplicate artwork.

Keep sidebar icons monochrome on a transparent background. File icons
follow their own language conventions.
