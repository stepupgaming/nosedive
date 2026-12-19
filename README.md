<img src="docs/banner.webp" alt="Nosedive, voice control for Windows that runs on your own PC.">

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
| "What's 15 percent off 89?" | shows the answer beside the turbine |
| "Turn it down", "Pause", "Next song" | volume and media keys |
| "I need to do some sums" | works out that you want the calculator |
| "Open Word, no, Excel" | opens Excel |
| "Undo that" | takes back everything the last command did |

It never presses Enter, and it won't send, delete or buy anything. Closing a window is a normal close, so a program with unsaved work still asks first.

## Talking

- **Push-to-talk** is the default. Hold Right Ctrl while you talk. The microphone only records while you hold it.
- **Your own keys.** Click the dots under the turbine, or pick Settings in the tray menu. Click a box and press the keys you want. Mouse buttons and combinations work too.
- **Hands-free** is an experiment, and you can switch it on in the settings. The microphone stays on, and a small trained part judges from your voice whether you're done or just thinking. Sometimes it acts too early, then corrects itself when you go on.
- Ctrl+Shift+Space turns it on and off. Pressing Esc twice turns it off as well.

## Setup

You need Windows 11, an NVIDIA RTX 50 card with 16 GB, 32 GB of RAM (the model uses about 20) and 45 GB free on an SSD.

Run the installer from the [releases](https://github.com/stepupgaming/nosedive/releases). The first time Nosedive starts, it asks which model you want:

| Choice | Download |
| --- | --- |
| Qwen4-35B, as Qwen made it | 39 GB |
| Qwen4-35B abliterated, which rarely refuses | 39 GB |
| Your own Qwen4-35B-A3B `.basalt` file | 4.8 GB for the ear, or nothing if the file has one |

Then it checks your PC, downloads what is missing and starts. That includes [Basalt](https://github.com/stepupgaming/basalt), the engine that runs the model. You can pause the download or close the window, and it goes on where it stopped. After that, loading takes about 20 seconds from a fast SSD.

To change the model later, open the settings and click Change next to Model. The old one stays on your PC, so switching back needs no download.

The installer isn't signed, so Windows may warn you about it. Choose "More info", then "Run anyway".

### Build it yourself

Install [Bun](https://bun.sh) and [Rust](https://rustup.rs), then:

```sh
git clone https://github.com/stepupgaming/nosedive
cd nosedive
bun install
bun run tauri dev
```

`bun run tauri build` makes the installer. If you have your own build of Basalt, copy `nosedive.example.json` to `nosedive.json` and fill in where it and the model are. The setup is skipped then.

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

Next to your voice, the model knows which windows are open, the names of the buttons and links in front of you, and the last few things it did. That's how "close it" works. It gets the names through UI Automation, the same interface screen readers use. If it mishears one, such as "Martha" when the list says "Maria", it takes the name that sounds closest, as long as only one comes close.

If the words hold a change of mind, such as "no, wait", it reads them once more before it decides what to do.

When you ask about something you can see, it also gets a picture of the screen the front window is on. The picture is taken when you start talking and goes only to the model on your own PC. Nothing is saved. You can switch this off in the settings.

## Known problems

- It mishears names it doesn't know, and some apps with unusual names.
- It is only tested on one PC, in English.
- Programs that run as administrator ignore its typing and clicks.
- Windows only for now.

MIT licensed.
