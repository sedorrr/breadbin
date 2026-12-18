# C64 colours

Colours Breadbin in the colours of the Commodore computers. The plugin is pure styling: it has no program of
its own, reads nothing from your library and does not touch any device.

## How to use

1. Activate the plugin with **Turn on** – Breadbin immediately appears in the blue of the C64 start screen.
2. Under **Settings …** choose:
   - **Colours:** C64 start screen (blue/light blue), C128 (dark grey/light green), SX-64 (white/blue),
     green monitor or **own colours**.
   - **Own colours: background / text:** choose freely with the colour picker; applies when “Colours” is
     set to *own colours*. The plugin mixes surfaces, lines and selection from them.
   - **Accent colour:** colour for buttons, links and the selection – matching the colours, one of the
     C64 colours light blue, yellow, light green, cyan, light red, white, or an **own accent colour**
     (colour picker below).
   - **Buttons:** like Breadbin, square, round or as **C64 keys** (brown key caps, main buttons light like
     the function keys; the key goes down when pressed).
   - **Border:** a wide border around the window like the C64 screen border.
3. **Save** – the change applies at once. Additional windows that are already open (e.g. the remote control)
   pick it up the next time they open.

**Turn off** brings back Breadbin's usual colours.

## Permissions

- **Extend the interface** – only for the stylesheet. No program, no access to the library or devices.

## For plugin authors

The plugin shows how a style gets settings: Breadbin sets fields of type `choice` and `bool` as an attribute
on the `<html>` element (`data-c64-farben-palette="c128"`, `data-c64-farben-rahmen="on"`) and as a CSS variable
(`--c64-farben-palette`); fields of type `color` only as a CSS variable (`--c64-farben-grund: #352879`). The
stylesheet `farben.css` uses them to choose its colours, e.g.
`:root:root[data-c64-farben-palette="c128"] { --bg: #444444; … }` or `--bg: var(--c64-farben-grund)`.

Want to change more? Copy the folder `c64-farben`, give it an `id` of its own in `plugin.json` and adapt the
stylesheet as you like. The colour variables (`--bg`, `--panel`, `--text`, `--muted`, `--line`, `--accent`,
`--accent-text`, `--row-hover`, `--row-sel`, `--danger`) are the reliable way; buttons are reached with
`button`, main buttons with `button.primary`.

The interface is described in `docs/plugins.md` (section “Style plugins”).

Colour values: Pepto palette.
