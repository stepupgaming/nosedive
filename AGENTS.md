# Nosedive

Voice control for Windows: a Tauri 2 app whose Rust side does the work, with four small SvelteKit pages as windows. The model (Qwen4 with an ear) runs in Basalt, a separate server that the app starts.

## Commands

```bash
bun install                  # always bun
bun run tauri dev            # the app
bun run check                # Biome through Ultracite; `bun run fix` repairs
bun run typecheck
cd src-tauri && cargo test --lib
cd src-tauri && cargo run --example clips -- <folder>   # recorded commands through the real model, doing nothing for real
```

Run all the checks before a commit. `clips` needs the GPU; compare its score before and after any change to `listener.rs`, `prompt.rs` or `words.rs`.

## Where things are

| File in `src-tauri/src` | What it does |
| --- | --- |
| `listener.rs` | when to ask the model and when to act: push-to-talk and hands-free |
| `prompt.rs` | what the model is told |
| `words.rs` | tidying the heard words and finding corrections in them |
| `engine.rs` | starting Basalt, its web API, `nosedive.json` |
| `setup.rs` | the first start: downloads, checks on the PC, the user's own model file |
| `mic.rs` | the microphone, and recordings in its place |
| `keys.rs` | the user's own hotkeys |
| `actions.rs` | doing and undoing each action |
| `win.rs`, `screen.rs`, `eyes.rs` | Windows calls, UI Automation, and watching what is on screen |
| `look.rs` | the picture of the screen, and the rings, answers and clicks that come from it |
| `draw.rs` | drawings |
| `app.rs` | the windows, the tray and the commands the pages use |

The pages are in `src/routes`: `orb` (the turbine and its label; how it moves is in `src/lib/turbine.ts`), `sheet` (drawings over the screen), `settings` and `setup`. The art and the scripts that make the icon and the turbine (Blender) are in `tools/art`.

`cargo run --example hands -- "open paint" "left paint"` does actions for real and times them, then undoes them. It moves the windows and the keyboard of whoever is at the PC.

`cargo run --example install -- <model> <folder>` is the setup without its window. `NOSEDIVE_HOME` names the folder for the engine and `nosedive.json` in place of the app's own; point it at an empty one to try the first start, and any `nosedive.json` elsewhere is ignored.

Every download in `setup.rs` has a fixed address, its size and its SHA-256. For a new version of Basalt, change all three. `PYTHON` there is one whole version on purpose: each package needs a ready-made file for it.

## Rules

- It never presses Enter, sends, deletes or buys. `actions.rs` refuses clicks on such buttons; keep it that way.
- Everything that can be undone is, and what can't be undone waits until the command is certain.
- Nothing may leave the computer except what the user asked to open. Only the setup downloads anything.
- A new action needs: a line in `prompt.rs`, its verb in `actions.rs`, how to undo it, and a test.
- Text on screen is short and plain.

## Demos and tests without a microphone

A `nosedive.json` next to the program (or in the folder you start it from) counts before the one here. Its `browser` is the program to open pages with and its options, so a demo can have a clean profile.

`NOSEDIVE_SOUND` names a WAV file (16 kHz, mono) that plays in place of the microphone. `NOSEDIVE_HOLDS` says when the talk key is held, in seconds: `1.5-4, 9-11`.

Only one Nosedive runs at a time, and a second start opens the settings of the first. Before you test a build, quit the one in the tray. To end a test run, use `Stop-Process`: Git Bash's `kill` takes about 14 seconds.
