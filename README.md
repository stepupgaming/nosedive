<img src="docs/banner.webp" alt="Nosedive. Talk to your PC, it acts as you finish.">

# Nosedive

Hold a key, say what you want, let go. Your PC has usually done it within about half a second.

Everything runs on your own graphics card. [Qwen4-35B-A3B](https://huggingface.co/collections/babybirdprd/qwen4-35b-a3b-speech-input-6b260abf9f37e99b566cde9b) hears your voice directly, so there is no speech-to-text step in between, and your voice never leaves your computer.

## What you can say

| Say | It does |
| --- | --- |
| "Open Spotify and the calculator" | opens them, and usually starts on the first while you name the second |
| "Go to Wikipedia", "Search for flights to Oslo" | opens your browser there |
| "Type I'm running ten minutes late" | types into the text box you're in |
| "Click Settings", "Scroll down", "Go back" | works in the window in front |
| "Show Discord", "Close Notepad" | switches to or closes a window that is open |
| "Draw a rocket ship flying past the moon" | draws it over your screen |
| "Put this on the left", "Make Spotify bigger", "Minimize Discord" | moves the window |
| "Which of these is the cheapest?", "Circle the settings button" | looks at your screen, puts a ring around it and tells you |
| "Open the green one" | looks at your screen and clicks it |
| "What's 15 percent off 89?" | shows the answer beside the core |
| "Turn it down", "Pause", "Next song" | volume and media keys |
| "I need to do some sums" | works out that you want the calculator |
| "Open Word, no, Excel" | opens Excel |
| "Undo that" | takes back everything the last command did |

It never presses Enter, and it won't send, delete or buy anything. Closing a window is a normal close, so a program with unsaved work still asks first.

## Talking

- **Push-to-talk** is the default. Hold Right Ctrl while you talk. The microphone only records while you hold it.
- **Your own keys.** Click the dots under the core, or pick Settings in the tray menu. Click a box and press the keys you want. Mouse buttons and combinations work too.
- **Hands-free** is an experiment, and you can switch it on in the settings. The microphone stays on, and a small trained part judges from your voice whether you're done or just thinking. Sometimes it acts too early, then corrects itself when you go on.
- Ctrl+Shift+Space turns it on and off. Pressing Esc twice turns it off as well.

## Setup

You need Windows 11, an NVIDIA RTX 50 card with 16 GB, 32 GB of RAM (the model uses about 20) and 40 GB free on an SSD.

1. Download the `audio` build of [Basalt](https://github.com/stepupgaming/basalt/releases) and unpack it. This is the engine that runs the model.
2. Download one of the [model files that can hear](https://huggingface.co/collections/babybirdprd/qwen4-35b-a3b-speech-input-6b260abf9f37e99b566cde9b). It is a single `.basalt` file with Qwen4 and its ear together.
3. Install [Bun](https://bun.sh) and [Rust](https://rustup.rs), then get Nosedive:

   ```sh
   git clone https://github.com/stepupgaming/nosedive
   cd nosedive
   bun install
   cp nosedive.example.json nosedive.json
   ```

4. Open `nosedive.json` and fill in where Basalt and the model file are.
5. Run `bun run tauri dev`, or `bun run tauri build` for an installer.

Nosedive starts Basalt itself. Loading takes about 20 seconds from a fast SSD.

## How fast, and how often it's right

Measured on one PC with an RTX 5060 Ti 16 GB, by playing 117 recorded commands in real time and checking what the app decided to do. Many of them are hard on purpose: long pauses, "um", and changes of mind halfway.

| Recordings | Ended right | From the end of speech to the final action |
|---|---|---|
| A real person, 9 commands | 9 | 0.31 s typical, 0.69 s for the slowest tenth |
| Generated voices, 64 commands | 54 | 0.51 s typical, about 0.95 s for the slowest tenth |
| Generated voices, 44 hard ones | 36 | 0.72 s typical, 0.96 s for the slowest tenth |
| The same 44, hands-free | 39 | 0.69 s typical, 0.99 s for the slowest tenth |

"Typical" is the median of each set. The count is strict: 7 of the 18 misses with push-to-talk did something most people would accept, such as a search with the words in another order. The app was tuned on some of these recordings, so your own results may be worse. Looking at the screen adds about half a second.

What it gets wrong most: names that sound alike, and a change of mind that it mishears. Say "undo that" to take the last command back.

## How it works

While you hold the key, your voice goes into the model in small pieces, so it has already heard nearly everything when you let go. Each time you pause, it writes down the words it heard and what it would do. If you let go without adding anything, that answer is used at once.

Next to your voice, the model knows which windows are open, the names of the buttons and links in front of you, and the last few things it did. That's how "close it" works. It gets the names through UI Automation, the same interface screen readers use.

If the words hold a change of mind, such as "no, wait", it reads them once more before it decides what to do.

When you ask about something you can see, it also gets a picture of the screen the front window is on. The picture is taken when you start talking and goes only to the model on your own PC. Nothing is saved. You can switch this off in the settings.

## Known problems

- It mishears names it doesn't know, and some apps with unusual names.
- It is only tested on one PC, in English.
- Programs that run as administrator ignore its typing and clicks.
- Windows only for now.

## Credits

Built with [Sveltyzer](https://sveltyzer.pages.dev), [Tauri](https://tauri.app) and [Basalt](https://github.com/stepupgaming/basalt). The ear is the front end of Qwen3-Omni with a trained adapter. The artwork was made with Ideogram 4.6.

MIT licensed.
