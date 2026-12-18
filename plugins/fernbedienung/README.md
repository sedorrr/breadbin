# Remote control

A window of its own to remote-control your devices (Ultimate, BMC64, BMX, TeensyROM) and the VICE started by
Breadbin. You can move and resize the window freely; position and size are kept.

## How to use

1. Activate the plugin with **Turn on**, then **Open remote control …**.
2. Choose the **target** at the top (device or VICE). **Reload targets** adds newly set-up devices.
3. Operate:
   - **Picture** – the live picture of the target (where the device provides one).
   - **Buttons** – *Start selected game* (the game selected in the list), *Reset*, *Quit game*,
     *Pause / resume*, *Save picture*, *Power off*. Reset and power off ask first.
   - **Joystick** – choose the port and click directions/fire; with **arrow keys and space as joystick**
     you steer with the keyboard.
   - **Keys** and **text line** – press single C64 keys or type text and send it.
   - **Text buttons** – ready-made input such as `LOAD"*",8,1` with RUN.

Not every target can do everything; what a target cannot do is greyed out.

## Settings

- **Refresh picture every … ms** – smaller = smoother, but more network load.
- **Folder for pictures** – empty = folder “Pictures” in the plugin's data folder.
- **Own text buttons** – label and text; `\n` in the text stands for RETURN.

When you close the window, Breadbin releases all held input and stops the picture.

## Permissions

- **List devices** – to know the targets.
- **Remote-control devices** – picture, input, reset, starting and stopping games, power off. The plugin gets
  no passwords for this; the commands go through Breadbin.

## For plugin authors

An example of a window of its own (`panel`) with every element: picture, joystick, keyboard, text line and
buttons with `needs` and `confirm`. Breadbin handles picture, joystick and keys itself; the buttons arrive at the
plugin's internal action `button`, which then steers through `control.*`. Source: `src/main.rs`. The interface
is described in `docs/plugins.md`.
