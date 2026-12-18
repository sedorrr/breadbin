# Back up savegames

Fetches savegames from all devices to your computer. The plugin writes nothing to the devices; every state
becomes a file of its own, existing files are left alone.

## Where it looks

- **Breadbin's launch folder:** when starting a game Breadbin puts disks there as `Title_1a2b3c4d.d64`. If the
  content no longer matches the checksum in the name, the game has saved onto it – that is a savegame.
- **More folders** you enter: there every file matching your patterns whose content the library does not
  know counts as a savegame.

## Setting up

Under **Settings …**:

- **Target folder** – empty = folder “Savegames” in the plugin's data folder.
- **Back up changed disks in the launch folder** – on or off.
- **More folders on devices** – device and folder, e.g. a folder with highscore files.
- **Files in these folders** – patterns like `*.d64` or `*.sav`.

## Backing up

1. Press **Back up savegames …**.
2. The **preview** shows what will be fetched. Choose and carry it out.
3. Every state goes into the target folder with the start of its checksum in the name. A state that is
   already backed up is not fetched again.

Tip: under **Automation …** the backup can also run regularly.

## Permissions

- **Read the library** – to tell whether a file is a known game or a save.
- **List devices** and **read on devices** – to search the devices' folders.
- **Plans for local files** – to fetch saves to the computer. Only new files are created.

## For plugin authors

An example of `download` plans with the permission `plan.local`, of `library.known` (looking up many checksums
at once) and of searching several devices. Source: `src/main.rs` (action and plan), `src/suche.rs` (what counts
as a save). The interface is described in `docs/plugins.md`.
