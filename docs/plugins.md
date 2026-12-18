# Breadbin plugins – developer guide

*Deutsche Fassung: [plugins.de.md](plugins.de.md)*

This guide describes Breadbin's plugin interface (protocol 1, from Breadbin 0.9.9): how a plugin is built,
how it talks to Breadbin, what it may do and how it extends the interface. How to *use* plugins is covered by
the app's manual (section “Extensions”) and by each plugin's own guide.

## Contents

1. [The idea](#the-idea)
2. [Quick start: a plugin in Python](#quick-start-a-plugin-in-python)
3. [Plugin folder and installing](#plugin-folder-and-installing)
4. [Life of a plugin process](#life-of-a-plugin-process)
5. [plugin.json in detail](#pluginjson-in-detail)
6. [Permissions](#permissions)
7. [Protocol](#protocol)
8. [Breadbin's methods (plugin → Breadbin)](#breadbins-methods-plugin--breadbin)
9. [Result of an action](#result-of-an-action)
10. [Plans: changing files](#plans-changing-files)
11. [Automatic runs](#automatic-runs)
12. [Remote control and windows](#remote-control-and-windows)
13. [Extending the interface](#extending-the-interface)
14. [Style plugins](#style-plugins)
15. [The plugin's guide](#the-plugins-guide)
16. [Plugins in Rust: the SDK](#plugins-in-rust-the-sdk)
17. [Troubleshooting](#troubleshooting)
18. [Limits at a glance](#limits-at-a-glance)
19. [Bundled plugins as examples](#bundled-plugins-as-examples)

## The idea

A plugin is a **program of its own**, in any language (Rust, Python, Go, …). Breadbin starts it, talks to it
over stdin/stdout and stops it again. There is no library you have to link: if you can read and write JSON,
you can build a plugin.

**Principle: the plugin reads and proposes, Breadbin writes.**

- A plugin gets **no device passwords** and opens no connections to devices of its own. It reads through
  Breadbin's methods (list folders, compute checksums, search the library).
- To change files, a plugin returns a **plan**. Breadbin checks it, shows it as a preview, backs up every file
  it overwrites or deletes and records everything in the **history**, from where it can be restored.
- Whatever a plugin adds to the interface (columns, cards, buttons, windows) **Breadbin draws itself**.
  Plugins deliver data, never HTML or JavaScript. The one exception is a stylesheet (CSS) that only changes
  the look.
- Every plugin starts **switched off**. When it is switched on, Breadbin lists the permissions it asks for.
  Breadbin refuses methods whose permission was not requested.

A plugin still runs as an ordinary program with the user's rights – it could access files bypassing
Breadbin. Permissions govern what it may do *through Breadbin*; it still has to be trusted.

## Quick start: a plugin in Python

The folder [`beispiel-plugin`](beispiel-plugin) holds a complete plugin without third-party libraries. It has
four actions: “Overview …” shows devices and lists, “Show titles” appears for marked games and lists their
titles, “Count formats” sits at every list (“Manage lists …” dialog), “Device details” in every device's ⋯
menu. The `plugin.json` below is shortened.

`plugin.json`:

```json
{
  "protocol": 1,
  "id": "beispiel",
  "version": "1.0.0",
  "name": {"de": "Beispiel", "en": "Example"},
  "description": {"de": "Zeigt Geräte und Listen …", "en": "Shows devices and lists …"},
  "run": {"interpreter": "python3", "script": "main.py"},
  "permissions": ["devices.read", "library.read"],
  "actions": [
    {"id": "overview", "context": "global", "label": {"de": "Übersicht …", "en": "Overview …"}},
    {"id": "titles", "context": "selection", "label": {"de": "Titel zeigen", "en": "Show titles"}}
  ],
  "settings": [
    {"key": "greeting", "type": "string", "label": {"de": "Begrüßung", "en": "Greeting"}, "default": "Hallo"}
  ]
}
```

The heart of `main.py` is a loop over the lines of stdin. Each line is a JSON-RPC message; the answer is
again one line on stdout:

```python
for line in sys.stdin:
    msg = json.loads(line)
    if msg["method"] == "initialize":
        reply(msg["id"], {"protocol": 1})
    elif msg["method"] == "action.run":
        reply(msg["id"], run(msg["params"]["action"], msg["params"].get("context") or {}))
    elif msg["method"] == "shutdown":
        reply(msg["id"], None)
        break
```

During `action.run` the plugin may ask questions itself, e.g. `call("devices.list")`: send a request with an
`id` of its own and read the next line with that `id` as the answer. `call()` in `main.py` shows how in 15
lines.

Try it: copy the folder `beispiel-plugin` into Breadbin's plugin folder (the path is shown at the bottom of the
“Extensions” section), reopen Breadbin, switch the plugin on, press “Overview …”. `python3` has to be on the
search path (on Windows perhaps `"interpreter": "python"` or `"py"`).

## Plugin folder and installing

```
plugins/
  my-plugin/
    plugin.json      required: describes the plugin
    my-plugin        program (or main.py, my-plugin.exe …)
    README.md        guide (optional)
    theme.css        stylesheet (optional)
```

- **Your own plugins** live in the folder `plugins` inside Breadbin's data folder. The “Extensions” section
  shows the exact path. Breadbin reads the folder every time it lists the plugins; if a new plugin does not
  show up, restart Breadbin.
- **Bundled plugins** live in the app's resources. If an `id` exists twice, the bundled one wins; the second
  folder appears as “Broken” with a reason.
- A folder whose `plugin.json` cannot be read or fails the checks also appears as “Broken”, with the error –
  handy while developing.
- Breadbin installs **nothing from the internet**. Sharing a plugin means sending the folder as a ZIP.
- Each plugin gets a **data folder of its own**, `<data folder>/plugin-data/<id>`; Breadbin creates it and
  passes it in `initialize`. The plugin may store whatever it likes there (state, lists, caches).
- Settings and on/off are stored by Breadbin; they survive updating the plugin folder.

## Life of a plugin process

Breadbin starts the program **anew for every call** and stops it afterwards. A plugin should therefore not
expect state in memory but keep it in its data folder.

| Occasion | Sequence |
| --- | --- |
| Action without a plan | start → `initialize` → `action.run` → `shutdown` |
| Action with a plan | start → `initialize` → `action.run` (returns plan) → preview for the user; row buttons in the preview call further `action.run` in the **same** process → after applying, `plan.applied` → `shutdown`. If the user discards the preview, only `shutdown`. |
| Action with a window (`panel`) | start → `initialize` → `action.run` (returns window) → the process **stays alive** while the window is open; buttons in the window call `action.run` in the same process. If it crashes, Breadbin restarts it at the next button. Window closed → `shutdown`. |
| Section in the detail view | start → `initialize` → `action.run` → `shutdown`, each time it is opened |
| Automatic run | like “action with a plan”, but without preview (see [Automatic runs](#automatic-runs)) |

Times:

- `initialize` must be answered within **10 s**, otherwise Breadbin gives up with an error message.
- `action.run` has no fixed time limit. When the user presses “Cancel”, Breadbin sends `$/cancel` and kills
  the program after **5 s** if it is still running.
- After `shutdown` Breadbin waits at most **3 s**, then the program is killed.

Breadbin starts the program with the plugin folder as working directory; on Windows without a console
window.

## plugin.json in detail

```json
{
  "protocol": 1,
  "id": "my-plugin",
  "version": "1.0.0",
  "name": {"de": "Mein Plugin", "en": "My plugin"},
  "description": {"de": "…", "en": "…"},
  "author": "…",
  "license": "GPL-3.0-or-later",
  "help": {"de": "LIESMICH.md", "en": "README.md"},
  "run": {"windows": "my-plugin.exe", "macos": "my-plugin", "linux": "my-plugin"},
  "permissions": ["library.read"],
  "actions": [ … ],
  "settings": [ … ],
  "ui": { … }
}
```

| Field | Required | Meaning |
| --- | --- | --- |
| `protocol` | yes | Always `1`. Breadbin refuses other values. |
| `id` | yes | Identifier, only `a-z`, `0-9`, `-`, `_`, at most 64 characters. Must never change (settings, data folder and column values hang on it). |
| `version` | yes | Free text, e.g. `1.2.0`. |
| `name` | yes | Name shown. |
| `description` | no | One or two sentences. The list shows two lines, the guide window everything. |
| `author`, `license` | no | Shown in the guide window. |
| `help` | no | Guide per language, see [The plugin's guide](#the-plugins-guide). |
| `run` | yes¹ | How the program is started. |
| `permissions` | no | List of [permissions](#permissions). |
| `actions` | no | What the user can trigger. |
| `settings` | no | Fields of the settings form. |
| `ui` | no | Interface extensions, needs `ui.extend`. |

¹ Left out only by style-only plugins (only `ui.style`, no actions, columns, sections or cards).

**Texts** (`name`, `label` …) are either a string (used for both languages) or `{"de": …, "en": …}`. If one
language is missing, Breadbin uses the other.

### run

- A program per system: `{"windows": "x.exe", "macos": "x", "linux": "x"}`. Only list the systems you have a
  program for. On macOS and Linux the file must be executable.
- A script with an interpreter: `{"interpreter": "python3", "script": "main.py"}`. The interpreter is looked
  up on the search path.

All paths are relative to the plugin folder and must stay inside it (no `..`, no absolute paths).

### actions

```json
{"id": "sync", "context": "global", "label": {"de": "Abgleichen …", "en": "Sync …"},
 "automatic": true, "choose": {"key": "profile", "setting": "profiles", "field": "name"}}
```

| Field | Meaning |
| --- | --- |
| `id` | Unique within the plugin. |
| `context` | Where the action appears, see below. |
| `label` | Button text. A trailing “…” tells the user that something follows. |
| `automatic` | May be set up as an automatic run under “Automation …”. |
| `choose` | Let the user pick an entry of a `group_list` setting first. The chosen value of `field` arrives as `context[key]`. With only one entry Breadbin does not ask. |

| `context` | Appears | `context` in `action.run` |
| --- | --- | --- |
| `global` | Button at the plugin in the “Extensions” section; as a button on a card if listed there | `{}` |
| `selection` | Detail view, view of marked games, right-click menu of the list | `{"sha1": "<first>", "sha1s": [all versions or all marked]}` |
| `internal` | nowhere directly; for sections, preview row buttons and window buttons | depends on the caller (see there) |
| `list` | button at every list in the “Manage lists …” dialog (the dialog closes when it starts) | `{"list_id": n}` |
| `device` | entry in the ⋯ menu of every device row | `{"device_id": n}` |

On top come the values chosen with `choose` and, in automatic runs, `"unattended": true`.

### settings

Breadbin builds the “Settings …” form from these, stores the values and sends them on every start in
`initialize.settings` – filled up with the `default` of fields not stored yet.

```json
{"key": "target", "type": "folder", "label": {"de": "Zielordner", "en": "Target folder"}, "default": ""}
```

| `type` | Form | Value in `settings` |
| --- | --- | --- |
| `string` | text field | `"text"` |
| `bool` | tick box | `true` / `false` |
| `color` | colour picker | `"#rrggbb"` (`default` must have this form) |
| `choice` | pick from `choices` | one of the `choices` |
| `folder` | folder on the computer (with “Choose …”) | `"/path"` |
| `device` | a device from Breadbin | device number or `null` |
| `device_folder` | folder on a device | `"/USB0/Games"` |
| `folder_or_list` | folder on the computer or a list from Breadbin | `"/path"` or `"list:<number>"` |
| `patterns` | patterns, one per line | `["*.d64", "Demos/*"]` |
| `formats` | Breadbin formats to tick | `["prg", "d64", "crt", …]` |
| `device_folders` | several device/folder pairs | `[{"device": 1, "path": "/USB0/…"}]` |
| `group_list` | list of entries with fields of their own (`fields`), e.g. profiles | `[{…}, {…}]` |

- `choice`: `choices` is required. `choice_labels` names the values:
  `"choice_labels": {"c128": {"de": "C128 (grau)", "en": "C128 (grey)"}}`; keys must be in `choices`.
- `group_list` only at the top level; its `fields` may use every other type.
- Two keys mean something to Breadbin itself when the plugin returns plans: `backup_dir` (backup folder,
  empty = `sicherungen` in Breadbin's data folder) and `verify_hash` (check the checksum after every write,
  not only the size). Offering these keys lets the user set them.

## Permissions

| Permission | Allows |
| --- | --- |
| `library.read` | Read the library: `library.search`, `library.details`, `library.known`, `lists.all`, `lists.items`, `source.files` |
| `devices.read` | List of devices: `devices.list` (without passwords) |
| `device.read` | Read on devices: `device.list_dir`, `device.hash` |
| `plan.device` | Plans that change devices (`upload`, `overwrite`, `delete`, `mkdir`) |
| `plan.local` | Plans with files on the computer (`copy_local`, `download`) – new files only |
| `device.control` | Remote-control devices and the VICE started by Breadbin (`control.*`), windows (`panel`) |
| `ui.extend` | Columns, sections, cards, stylesheet (`ui.*`) |

Usable without a permission: `journal.results`, `progress`, `log`, actions returning messages and tables.
A plugin asking only for what it needs gets a shorter question when switched on – and users are more
willing to switch it on.

## Protocol

- **JSON-RPC 2.0**, one message per line, UTF-8, line end `\n`. No line breaks inside a message (plain
  `json.dumps` without `indent` is fine).
- **Both sides** may send requests. While Breadbin waits for the answer to `action.run`, the plugin may send
  as many requests of its own as it likes; Breadbin answers each one immediately. Choose your own `id`s
  freely (number or text); they only need to be unique within the process.
- **stdout** belongs to the protocol. Everything else (debugging, output) goes to **stderr**; Breadbin keeps
  the last 2000 lines and appends the last five to every error message of the plugin.

### Breadbin → plugin

| Method | Parameters | Answer |
| --- | --- | --- |
| `initialize` | `{protocol, breadbin, lang, data_dir, settings, os}` | `{"protocol": 1}` |
| `action.run` | `{action, context}` | [Result of an action](#result-of-an-action) |
| `plan.applied` | `{plan_id, results: [OpResult]}` | `null` |
| `shutdown` | – | `null`, then exit |
| `$/cancel` | notification (no `id`) | – |

- `initialize`: `breadbin` is the version (“0.9.9”), `lang` `"de"` or `"en"` (language of the interface;
  still best to return messages in both languages), `data_dir` the plugin's data folder, `os` `"windows"`,
  `"macos"` or `"linux"`.
- `plan.applied`: after a plan was applied. `OpResult`: `{op_id, ok, error?, skipped, dst_size, dst_modify}`.
  Useful for remembering size and time of written files for the next sync.
- `$/cancel`: the user cancelled. The plugin should stop its work soon and answer with an error. Answers to
  its own requests may not arrive after the cancel.

### Errors

Errors come as `{"error": {"code": …, "message": "…"}}`. Breadbin shows a plugin's message to the user – so
word it clearly.

| Code | Meaning |
| --- | --- |
| -32601 | unknown method |
| -32602 | invalid parameters (the message says why) |
| -32603 | internal error (e.g. device not reachable) |
| -32001 | permission missing in the manifest |
| -32002 | cancelled by the user |

## Breadbin's methods (plugin → Breadbin)

### Devices

**`devices.list`** `{}` → list of devices (`devices.read`):

```json
[{"id": 1, "name": "Elite II", "kind": "ultimate", "host": "192.0.2.20",
  "upload_dir": "/USB0/Breadbin", "has_mtime": true}]
```

`kind`: `ultimate`, `bmc64`, `bmx`, `teensyrom`. `upload_dir` is Breadbin's launch folder – no plan may write
there. `has_mtime`: does the device report modification times (so far only the Ultimate)?

**`device.list_dir`** `{device_id, path, recursive?}` → entries sorted by path (`device.read`):

```json
[{"path": "/USB0/Games/giana.d64", "is_dir": false, "size": 174848, "modify": 20261211143000}]
```

`path` is absolute (`/USB0/…`), without `.` and `..`. `modify` is `YYYYMMDDhhmmss` by the device's clock, or
`0`. Recursive listings stop at 200,000 entries. Breadbin keeps one connection per device open for the
duration of the call; many small requests are still slow (FTP commands on the Ultimate take 1–4 s).

**`device.hash`** `{device_id, path}` → `{"sha1": "…", "size": n}` (`device.read`). Downloads the file (at most
16 MB) and computes its SHA-1. Expensive – use it only when size and time are not enough.

### Library

**`library.search`** `{query, limit?}` → game rows as in Breadbin's list (`library.read`). `query` works like
the search field, `limit` defaults to 100, at most 5000. Main fields per row: `sha1`, `title`, `format`,
`size`, `year`, `publisher`, `genres`, `kind` (`null` = game, otherwise `demo`, `intro` …), `favorite`,
`launch_count`, `variants` (all versions).

**`library.details`** `{sha1}` → everything about one content: `row` (as above), `md5`, `crc32`, `entries`
(directory of a disk), `locations` (where the file is: `source_label`, `source_location`, `path`, `member`),
`meta` (description, developer, players …), `media`.

**`library.known`** `{sha1s: […]}` → those checksums the library knows (lower case). Up to 100,000 per call.
Fast – good for sorting a device's files into “known” and “unknown”.

**`lists.all`** `{}` → `[{"id": 3, "name": "Favourites", "count": 12}]` – the user's own lists.

**`lists.items`** `{list_id}` → `[{"sha1", "title", "format", "size"}]`.

**`source.files`** `{location}` → scanned files of a source: `[{"path", "member", "size", "sha1"}]`.
`location` is the source's location as Breadbin stores it (local folder or e.g. `ftp://host/USB0/Games`).
`member` is the file inside an archive, otherwise empty.

### Other

**`journal.results`** `{plan_id}` → `[OpResult]` of an earlier run of this plugin.

**`progress`** (notification) `{done, total, text}` – progress in the status bar.

**`log`** (notification) `{level, text}` – a line in the log (`level`: `info`, `warn`, `error`).

The methods for the interface and remote control are described in their own sections.

## Result of an action

`action.run` answers with an object; every part is optional:

```json
{
  "messages": [{"de": "3 Spiele gefunden.", "en": "Found 3 games."}],
  "table": {"columns": [{"de": "Titel", "en": "Title"}, "Format"],
            "rows": [["Giana Sisters", "D64"], ["Paradroid", "PRG"]]},
  "plan": { … },
  "panel": { … }
}
```

- `messages`: short messages; Breadbin shows them in the status bar (several joined with “·”).
- `table`: a table; cells are text.
- `plan`: proposed file changes, see [Plans](#plans-changing-files).
- `panel`: a window, see [Remote control](#remote-control-and-windows). With `panel`, a `plan` returned at the
  same time is ignored.

An empty object `{}` is fine (Breadbin says “Nothing to do.”).

## Plans: changing files

```json
{
  "title": {"de": "Abgleich „Spiele“", "en": "Sync 'Games'"},
  "view": "list",
  "roots": [{"device": 1, "path": "/USB0/Games"}],
  "ops": [
    {"id": "1", "op": "upload", "src": {"local": "/Users/me/c64/giana.d64"},
     "dst": {"device": 1, "path": "/USB0/Games/giana.d64"}, "size": 174848,
     "reason": "new", "checked": true},
    {"id": "2", "op": "upload", "src": {"sha1": "1f0c…"},
     "dst": {"device": 1, "path": "/USB0/Games/paradroid.prg"}, "size": 33021,
     "reason": "in_list", "checked": true},
    {"id": "3", "op": "delete", "dst": {"device": 1, "path": "/USB0/Games/old.prg"},
     "reason": "device_only", "checked": false}
  ],
  "notes": [{"path": "/USB0/Games/save.d64", "reason": "changed_on_device"}],
  "row_actions": [{"id": "ignore", "label": {"de": "In Zukunft ignorieren", "en": "Ignore from now on"},
                   "reasons": ["device_only", "changed_on_device"]}]
}
```

### Operations

| `op` | Permission | `src` | `dst` | Effect |
| --- | --- | --- | --- | --- |
| `upload` | `plan.device` | local or `sha1` | device | file to the device; if it exists, it is backed up first |
| `overwrite` | `plan.device` | local or `sha1` | device | like `upload`, explicitly to replace |
| `delete` | `plan.device` | – | device | delete a file (backed up first); never folders |
| `mkdir` | `plan.device` | – | device | create a folder (`upload` creates missing folders by itself anyway) |
| `copy_local` | `plan.local` | local | local | copy on the computer, only into a **new** file |
| `download` | `plan.local` | device | local | fetch from the device, only into a **new** file |

Locations (`src`, `dst`, `roots`): `{"local": "/absolute/path"}`, `{"device": 1, "path": "/USB0/…"}` or
`{"sha1": "…"}` (content from the library; Breadbin fetches it wherever it is – archives included).

### Rules Breadbin checks

- Every target must lie below one of the `roots`. A device root needs a drive **and** a folder
  (`/USB0/Games`, not `/USB0`) and must not overlap Breadbin's launch folder.
- No `..`, no control characters, device paths absolute.
- Files on the computer are never overwritten or deleted.
- At most 64 MB per file. Breadbin skips empty files (devices cannot store 0-byte files).
- Breadbin removes invalid operations from the plan and lists them in the preview under “Not accepted”
  with a reason. An invalid root rejects the whole plan.

### Preview and applying

- `reason` is a fixed reason that Breadbin translates and groups the preview by: `new`, `changed`, `in_list`,
  `device_only`, `not_in_list`, `changed_on_device`, `empty_file`, `excluded`, `identical`. Other values are
  shown unchanged; add free text in `text`.
- `checked`: ticked in the preview. **Never pre-tick deletions** – Breadbin asks separately from 20 ticked
  deletions anyway.
- `size` is shown in the preview and used for the progress display.
- `view`: `list` (default) or `tree` (as a target tree, e.g. for sorting plugins).
- `notes`: hints without an operation, e.g. “changed on the device, not overwritten”.
- `row_actions`: buttons at rows with the given reasons. A click calls the action `id` (context `internal`,
  must be in `actions`) in the same process with the original context plus `"op": <the operation>`. The
  answer may contain `messages`.

When applying, Breadbin first copies every file it overwrites or deletes into the backup folder; if that
fails, the operation is not carried out. After writing it checks the size (with `verify_hash` also the
checksum) and retries what failed. It serves several devices at once (at most four, one connection per
device). Then the plugin gets `plan.applied`. The run is listed in the **history**; from there backups can be
written back and newly created files removed.

## Automatic runs

Actions with `"automatic": true` can be run by the user under “Automation …” at program start and/or at a
time on chosen weekdays, optionally waking the device before and powering it off afterwards. They only run
while Breadbin is open; a missed time lapses (15 minutes of leeway).

The context then contains `"unattended": true`. There is no preview: Breadbin only carries out operations
with `"checked": true` and **never deletes** (`delete` is rejected). In an unattended run a plugin should only
pre-tick what is safe without asking.

## Remote control and windows

With `device.control` a plugin may control devices and the VICE last started by Breadbin.

**`control.targets`** `{}` →

```json
[{"id": "device:1", "name": "Elite II", "kind": "ultimate",
  "caps": {"screen": true, "joystick": true, "keyboard": true, "text": true, "reset": true,
           "stop": true, "pause": true, "launch": true, "power_off": true}},
 {"id": "vice", "name": "VICE", "kind": "vice", "caps": {"text": true, "reset": true, …}}]
```

`caps` lists only what Breadbin really does for that kind of device. All other methods take `target` (an `id`
from above):

| Method | Parameters | Answer |
| --- | --- | --- |
| `control.screen` | `{target, crop}` | `{"png": "<Base64>"}`; `crop: true` cuts off the border |
| `control.input` | `{target, events: [InputEvent]}` | `null` |
| `control.text` | `{target, text}` | `null`; types into the keyboard buffer, `\n` = RETURN |
| `control.reset` | `{target}` | `null` |
| `control.stop` | `{target}` | `null`; ends the running game like “Stop game” |
| `control.pause` | `{target, on}` | `null` |
| `control.launch` | `{target, sha1}` | `{"message": "…"}`; starts a content from the library |
| `control.power_off` | `{target}` | `null` |

`InputEvent` in the format of the Ultimate's REST interface:

```json
{"kind": "joystick", "port": 2, "transition": "press", "inputs": ["up", "fire"]}
{"kind": "keyboard", "transition": "tap", "inputs": ["left_shift", "f1"]}
{"kind": "release_all"}
```

`transition`: `press` (hold), `release`, `tap` (short). Joystick: `up`, `down`, `left`, `right`, `fire`, port 1
or 2. Keys (1–8 per event): names of the C64 keyboard such as `a`…`z`, `0`…`9`, `return`, `space`,
`run_stop`, `f1`/`f3`/`f5`/`f7`, `left_shift`, `right_shift`, `commodore`, `ctrl`, `cursor_up_down`,
`cursor_left_right`, `inst_del`, `clr_home`, `arrow_left`, `arrow_up`, `pound`, `plus`, `minus`, `star`,
`slash`, `equals`, `colon`, `semicolon`, `comma`, `period`, `at`; `restore` only on its own with `tap`.
VICE only takes keys through the keyboard buffer (`control.text`) and no joystick.

### A window of its own (`panel`)

Instead of a plan an action may return a window. Breadbin opens it as an app window of its own (freely
movable and resizable, position and size are remembered; one per plugin action – if it is already open,
Breadbin brings it to the front).

```json
{"panel": {
  "title": {"de": "Fernbedienung", "en": "Remote control"},
  "targets": [], "target": "device:1",
  "elements": [
    {"type": "screen", "interval_ms": 500},
    {"type": "joystick"},
    {"type": "keyboard"},
    {"type": "text", "label": {"de": "Text tippen", "en": "Type text"}},
    {"type": "buttons", "buttons": [
      {"id": "reset", "label": "Reset", "needs": "reset",
       "confirm": {"de": "Wirklich zurücksetzen?", "en": "Really reset?"}},
      {"id": "load", "label": "LOAD\"*\",8,1", "needs": "text", "args": {"text": "LOAD\"*\",8,1\n"}}
    ]}
  ]}}
```

- `targets`: targets the window lets you switch between (empty = all); `target`: preselected.
- `screen` (picture, `interval_ms` default 500, at least 200), `joystick`, `keyboard` and `text` are handled by
  Breadbin itself – without a detour through the plugin, so they are fast.
- `buttons`: each button calls the action `id` (must be in `actions`, sensibly with context `internal`) in
  the running process with `{"target": "<target>", "args": <args>, "selection": [<sha1s chosen in Breadbin>]}`.
  `needs` greys the button out on targets without that capability, `confirm` asks first. Messages in the
  answer are shown in the window.
- When the user closes the window, Breadbin releases all inputs and stops the process.

## Extending the interface

With `ui.extend` and a `ui` section in `plugin.json`:

```json
"ui": {
  "columns":  [{"id": "pin", "label": "📌", "title": {"de": "Gemerkt am", "en": "Pinned on"}, "align": "left"}],
  "sections": [{"id": "info", "label": {"de": "Merkzettel", "en": "Pin list"}, "action": "info"}],
  "cards":    [{"id": "stand", "label": {"de": "Merkzettel", "en": "Pin list"}, "actions": ["clear"]}],
  "style":    "theme.css"
}
```

Identifiers (`id`) only `a-z`, `0-9`, `-`, `_`, at most 32 characters. Everything shows only while the plugin
is switched on. After every action Breadbin reloads columns and cards.

### Buttons at games

Actions with context `selection` appear in the detail view (“Extensions for this game”), in the view of marked
games and in the right-click menu of the list. They get `{"sha1", "sha1s"}` – in the detail view all versions
of the game, otherwise all marked ones. This needs no `ui.extend`.

### Columns

A column in the game list. The plugin sets the values (e.g. in an action):

**`ui.set_values`** `{column, values: {sha1: value | null}}` → `{"count": n}`.
A value is text (at most 120 characters) or `{"text": "11/12/2026", "sort": "2026-12-11"}`; `null` removes the
row's value.

**`ui.clear_values`** `{column}` – remove all values of the column.

Breadbin stores the values, so the list needs no running plugin. A row shows the value of the first of its
versions that has one. Clicking the column header sorts: rows with a value first, by `sort` or else by
`text`.

### Sections in the detail view

A collapsible section. When it is opened, Breadbin calls the named action (context `internal`) with
`{"sha1", "sha1s"}` in a short process of its own. The answer may only contain `messages` and `table`.

### Cards in the sidebar

A collapsible card in the sidebar, right above the “Extensions” section. Buttons = the listed global actions.

**`ui.set_card`** `{card, text, games?}` – `text` (at most 600 characters, string or `{"de","en"}`) and
optionally up to 100 games `[{"sha1", "note"}]`. Breadbin shows each title from the library with `note`
behind it; a click opens the game. Games no longer in the library are left out.

## Style plugins

`ui.style` names a CSS file in the plugin folder. Breadbin loads it after its own stylesheet, in plugin and
guide windows too. `@import` is dropped, outside addresses (web fonts, images from the net) are blocked.

The reliable way are the colour variables from `ui/style.css`: `--bg`, `--panel`, `--text`, `--muted`,
`--line`, `--accent`, `--accent-text`, `--row-hover`, `--row-sel`, `--danger`. Buttons are reached with
`button`, main buttons with `button.primary`. Other class names may change between versions.

A style-only plugin needs no program (leave out `run`) and no actions. Breadbin hands its **settings** to the
stylesheet:

| Field type | Attribute on `<html>` | CSS variable |
| --- | --- | --- |
| `choice` | `data-<plugin>-<key>="value"` | `--<plugin>-<key>: value` |
| `bool` | `data-<plugin>-<key>="on"` or `"off"` | `--<plugin>-<key>: on` |
| `color` | – | `--<plugin>-<key>: #rrggbb` |

Example from `c64-farben`:

```css
:root:root[data-c64-farben-palette="c128"] { --bg: #444444; --text: #9ae29b; }
:root:root[data-c64-farben-palette="eigene"] { --bg: var(--c64-farben-grund); --text: var(--c64-farben-schrift); }
```

(`:root:root` raises the specificity so the rule safely wins over Breadbin's own `:root`.) After “Save” in the
settings the change applies at once in the main window.

## The plugin's guide

```json
"help": {"de": "LIESMICH.md", "en": "README.md"}
```

One file per language in the plugin folder, Markdown (`.md`) or plain text (`.txt`), at most 256 KB. The button
“Guide …” opens a window of its own with description, permissions, everything the plugin offers and this
guide. Understood are headings, paragraphs, lists (nested and numbered too), code (`` `…` `` and blocks with
```` ``` ````), **bold**, *italic* and links with `https://`/`http://` (open in the browser). HTML in the file
is shown as text.

A proven layout: one sentence on what the plugin does → “Setting up” → “How to” (numbered) → “Good to know”.

## Plugins in Rust: the SDK

The crate `breadbin-plugin-sdk` (folder `plugin-sdk` in the repository) handles protocol and types:

```rust
use breadbin_plugin_sdk::*;

struct Mine;

impl Plugin for Mine {
    fn run(&mut self, p: RunParams, host: &mut Host) -> anyhow::Result<ActionResult> {
        let devices = host.devices()?;
        Ok(ActionResult {
            messages: vec![Text::new(&format!("{} Geräte", devices.len()),
                                     &format!("{} devices", devices.len()))],
            ..Default::default()
        })
    }
}

fn main() -> anyhow::Result<()> { serve(Mine) }
```

- `Plugin`: `initialize(&InitParams)`, `run(RunParams, &mut Host)`, `plan_applied(AppliedParams, &mut Host)`.
- `Host`: `devices()`, `list_dir()`, `hash()`, `known()`, `journal_results()`, `control_targets()`,
  `control_screen()`, `control_input()`, `control_text()`, `control(method, target)`, `control_pause()`,
  `control_launch()`, `set_values()`, `set_cells()` (with `CellValue::sorted`), `clear_values()`, `set_card()`,
  `set_card_games()`, `progress()`, `log()`, `lang()`, `cancelled()` and `call(method, params)` for everything
  else.
- Types: `Manifest`, `Plan`, `Op`, `OpKind`, `Loc`, `Note`, `RowAction`, `Table`, `Panel`, `PanelElement`,
  `PanelButton`, `InputEvent`, `Caps` …
- `Manifest::parse` checks a `plugin.json` exactly like Breadbin – good for a test in your own plugin.

## Troubleshooting

- **Plugin shows as “Broken”:** the reason next to it names the problem in `plugin.json` (unknown
  permission, missing action, path outside the folder …).
- **“Unreadable answer”:** something other than a JSON line ended up on stdout – usually debug output. Send
  everything that is not protocol to stderr.
- **Hangs at `initialize`:** no answer within 10 s, or stdout is buffered (`flush()` in Python, `fflush` in C).
- **Testing without Breadbin:** start the plugin by hand and type lines:
  `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocol":1,"breadbin":"0.9.9","lang":"en","data_dir":"/tmp","settings":{},"os":"macos"}}`
  Then `action.run`; answer the plugin's own requests by hand in the same way.
- **stderr:** on an error Breadbin shows the last five lines the plugin wrote to stderr – so note there what
  is going on.

## Limits at a glance

| What | Limit |
| --- | --- |
| Answer to `initialize` | 10 s |
| After “Cancel” | 5 s, then killed |
| After `shutdown` | 3 s, then killed |
| `device.list_dir` recursive | 200,000 entries |
| `device.hash` | 16 MB per file |
| `library.search` | 5000 rows (default 100) |
| `library.known` | 100,000 checksums per call |
| File in a plan | 64 MB |
| Devices served at once per plan | 4 |
| Extra question for deletions | from 20 |
| Column value | 120 characters |
| Card text | 600 characters, 100 games |
| Guide | 256 KB |
| Picture in a window | every 200 ms or less often |

## Bundled plugins as examples

| Plugin | Shows |
| --- | --- |
| [`abgleich`](../plugins/abgleich) | plans with roots, reasons, notes and row buttons; `group_list` profiles with `choose`; automatic runs; `plan.applied` as memory |
| [`spielstaende`](../plugins/spielstaende) | `download` plans (`plan.local`), `library.known`, searching several devices |
| [`fernbedienung`](../plugins/fernbedienung) | `device.control`, a window with picture, joystick, keyboard and buttons |
| [`merkzettel`](../plugins/merkzettel) | every part of `ui.extend`: buttons at games, a column with sort key, a section, a card with games |
| [`c64-farben`](../plugins/c64-farben) | a style-only plugin with choice, on/off and colour fields |
| [`beispiel-plugin`](beispiel-plugin) | the smallest complete plugin, in Python without libraries; actions in every context (`global`, `selection`, `list`, `device`) |
