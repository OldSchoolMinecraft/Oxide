# FPS Counter

Shows your frames per second in the top left corner, brought up to date twice a second. It
counts every frame, as the F3 screen does.

It hides with the rest of the HUD (F1), and while the F3 screen is open, which has the same
corner and shows the frame rate itself.

## Install

Copy this folder into `mods/local/` in Oxide's data folder (`%LOCALAPPDATA%\OxideClient` on
Windows, `~/.local/share/oxide-client` on Linux, `~/Library/Application Support/OxideClient`
on macOS), so that `mods/local/fps-counter/mod.json` exists, and start the client.

To move it or change its colour, edit `MARGIN` and `COLOR` at the top of
`scripts/main.luau`.
