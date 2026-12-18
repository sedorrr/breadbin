# Pin list

Pins games you want to look at or play later. The plugin is also an example of how plugins extend the
interface. It only reads what you pin and keeps it in its own data folder.

## How to use

1. Activate the plugin with **Turn on**.
2. Pin a game: press **📌 Pin** in the detail view, or select games in the list and choose **📌 Pin** from
   the right-click menu. All versions of a game are pinned.
3. Find pinned games:
   - **Column 📌** in the list shows the date. A click on the column header sorts, pinned games come first.
   - **Card “Pin list”** in the sidebar shows the count and the newest 100 games. A click on a title opens
     the game. The card folds like the other sections.
   - **Section “Pin list”** in the detail view tells since when the game is pinned.
4. Remove again: **Unpin** (detail view or right-click). **Clear pin list** on the card removes all.

## Good to know

- Turning it off hides column, card and buttons; the pin list stays saved and is back when you turn the
  plugin on again.
- Saved in `merkzettel.json` in the plugin's data folder.

## Permissions

- **Extend the interface** – for column, card, section and buttons. The plugin needs nothing else: it reads
  neither the library nor devices.

## For plugin authors

The pin list uses every part of `ui.extend`: actions with context `selection` (buttons at games), a column with
a sort key (`ui.set_values` with `{"text", "sort"}`), a section in the detail view (internal action `info`) and
a card with clickable games (`ui.set_card` with `games`). Source: `src/main.rs`, about 300 lines – a good
template for your own plugins. The interface is described in `docs/plugins.md`.
