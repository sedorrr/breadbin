# Sync

Syncs a folder on your computer or a list in Breadbin with a folder on a device (Ultimate, BMC64, BMX,
TeensyROM). New and changed files go over, savegames on the device stay. The plugin never writes by itself:
it proposes, you see a preview, Breadbin carries it out.

## Setting up

Under **Settings …** create one or more **profiles**:

- **Name** – shown in the choice when you sync.
- **Source** – a folder on your computer or one of your lists in Breadbin.
- **Device** and **target folder on the device**, plus **more targets** if you like (other devices or folders).
- **Only these files / Only these formats / Exclude** – patterns like `*.d64` or `Demos/*`, empty = all.
- **Overwrite existing files**: *only when changed* (default: only if the file on the computer changed since
  the last sync), *never* or *always*.
- **Files only on the device**: *suggest (not ticked)* or *ignore*.

General: **backup folder** (empty = Breadbin's data folder) and **check the checksum after writing** (safer,
but slower).

## Syncing

1. Press **Sync …** and choose a profile.
2. The **preview** shows every planned change. Tick or untick, then carry it out. Deletions are never ticked
   in advance.
3. Notes in the preview, e.g. “changed on device”: the device has saved into this file, it is not
   overwritten. With **Ignore in future** the sync stops asking about this file.

## Safety

- Before overwriting or deleting, Breadbin backs up the file; **History …** brings everything back.
- Under **Automation …** syncs can also run at program start or at a set time. Then there is no preview:
  Breadbin only carries out ticked changes and never deletes.

## Permissions

- **Read the library** – to use a list from Breadbin as the source.
- **List devices** and **read on devices** – to compare the target folder with the source.
- **Plans for devices** – to propose copying, replacing and deleting. Breadbin carries them out after your
  preview.

## For plugin authors

The Sync plugin shows the whole path of a plan: roots, fixed reasons, notes without an operation, row buttons
in the preview (`ignore`), profiles as a `group_list` picked before the start (`choose`), automatic runs
(`unattended`) and `plan.applied`, with which the plugin remembers size and time of the written files for the
next sync. Source: `src/main.rs` (flow), `src/regeln.rs` (decision per file), `src/filter.rs` (patterns and
formats). The interface is described in `docs/plugins.md`.
