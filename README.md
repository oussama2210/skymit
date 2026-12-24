<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/skymitt-logo-dark.svg">
    <img src="docs/brand/skymitt-logo.svg" alt="Skymitt" width="340">
  </picture>
</p>

<h2 align="center">Don't pay $100 a month for Skydive.</h2>

<p align="center">
  Skymitt is a free, open-source helping hand for your Windows PC.<br>
  Say what you want. It sees your screen, moves the pointer and does it, with the AI you already have.
</p>

<p align="center">
  <a href="https://github.com/oussama2210/skymit/releases/latest"><img src="https://img.shields.io/github/v/release/oussama2210/skymit?label=release&color=1787e8" alt="Latest release"></a>
  <a href="https://github.com/oussama2210/skymit/actions/workflows/ci.yml"><img src="https://github.com/oussama2210/skymit/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-1787e8" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-1787e8" alt="Windows 10 and 11">
  <img src="https://img.shields.io/badge/Rust-2024-0a222d?logo=rust" alt="Rust, edition 2024">
</p>

<p align="center">
  <a href="docs/media/launch-video.mp4?raw=true"><img src="docs/media/launch-preview.gif" alt="Skymitt finds an email, fixes a button in code and cuts a video" width="820"></a>
  <br>
  <a href="docs/media/launch-video.mp4?raw=true"><b>▶ Get the launch video</b></a> (1:20, with sound, 9 MB)
  <br>
  <sub>The apps and results are real. A script did the steps for the video, and they are shortened. The voices are AI. <a href="docs/media/sources.md">Sources</a></sub>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#start">Start</a> ·
  <a href="#skymitt-and-skydive">Skymitt and Skydive</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#case-study-from-336-to-77-seconds">Case study</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="#safety-and-privacy">Safety</a>
</p>

> **Early version.** It can make mistakes, and it does not ask before it sends or pays. Watch what it does.

## What it does

- **Works in the apps you have.** It opens them, clicks, types, scrolls, drags, draws and presses keys. It has general tools, not a script for each app.
- **Hears you and answers aloud.** Say "no, the other one" or "stop" while it works.
- **Needs no subscription of its own.** Use Codex with your ChatGPT plan, Gemini with your own key, or Claude Code and other AI programs over MCP.
- **Stops at once.** Press Ctrl+C or the stop button, or just move your mouse.
- **Asks before it deletes.** That rule is Rust code, so a web page cannot talk the AI out of it.

## Install

You need Windows 10 (version 2004 or newer) or 11 on a 64-bit Intel or AMD computer. None of these ways needs administrator rights.

### 1. Download

Get **[skymitt-windows-x64.zip](https://github.com/oussama2210/skymit/releases/latest/download/skymitt-windows-x64.zip)** from the [latest release](https://github.com/oussama2210/skymit/releases/latest), unpack it and open `skymitt.exe`.

The program is not signed yet, so Windows may warn you the first time. You can check that GitHub built the file from this code:

```powershell
gh attestation verify skymitt-windows-x64.zip --repo oussama2210/skymit
```

### 2. One line in PowerShell

```powershell
irm https://raw.githubusercontent.com/oussama2210/skymit/main/install.ps1 | iex
```

This [short script](install.ps1) downloads the latest release, compares its SHA-256, and adds Skymitt to the Start menu. Run it again to update.

### 3. With your AI agent

Clone this project, open the folder in Claude Code or Codex, and say:

> **Set this up for me.**

The agent follows [docs/setup.md](docs/setup.md). It builds Skymitt on your computer and connects itself to it.

### 4. From source

```powershell
git clone https://github.com/oussama2210/skymit
cd skymit
powershell -ExecutionPolicy Bypass -File setup.ps1
```

This needs [Git](https://git-scm.com) and about 3 GB of space, but no Visual Studio. Rust and everything else go into the folder `.dev` of the project.

### Connect Claude Code or Codex

Ways 3 and 4 do this by themselves. After way 2, run the line for your program. After way 1, use the place where you unpacked `skymitt.exe`.

```powershell
claude mcp add --scope user skymitt '--' "$env:LOCALAPPDATA\Programs\Skymitt\skymitt.exe" mcp
```

```powershell
codex mcp add skymitt '--' "$env:LOCALAPPDATA\Programs\Skymitt\skymitt.exe" mcp
```

Then restart it and say: "Use skymitt to open Calculator and work out 12 times 34."

## Start

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/media/window-dark.png">
    <img src="docs/media/window-light.png" alt="The window of Skymitt: a large Start button, a line to type a task, and the choice of the AI, the microphone and the answers" width="640">
  </picture>
</p>

1. **Choose the AI:**

   | | Gemini | Codex |
   |---|---|---|
   | You need | a [Gemini key](https://aistudio.google.com/apikey) | the Codex app and a ChatGPT plan |
   | It hears you | yes | with a [Deepgram](https://deepgram.com) key. Without one, you type |
   | It answers aloud | yes | with an [ElevenLabs](https://elevenlabs.io) key, which is optional |

2. **Paste your key.** Skymitt asks the service whether it works, and keeps it in the Windows Credential Manager.
3. **Press Start.** The window closes. Only a small cloud and Skymitt's pointer stay. Click the cloud and speak, or type a task.

Say "close yourself" and it leaves. The same works in a terminal, from the folder of `skymitt.exe`:

```powershell
.\skymitt.exe run "open Calculator and work out 412 divided by 16"
```

```powershell
.\skymitt.exe talk --with gemini
```

<p align="center">
  <img src="docs/media/social/launch-wide.png" alt="A helping hand for your PC. Three things to say: Find Maya's email. Fix the sign-up button. Cut the film to 20 seconds." width="820">
</p>

## Skymitt and Skydive

[Skydive](https://openai.com/index/meet-skydive/) is OpenAI's agent for the desktop. It inspired this project.

| | Skymitt | OpenAI Skydive |
|---|---|---|
| Price | Free. You pay only your AI service, if at all | ChatGPT Pro, [from $100 a month](https://chatgpt.com/pricing/) ¹ |
| Time per week | No limit of its own. Your AI service may have one | [About 5 hours](https://openai.com/index/meet-skydive/) on the $100 plan |
| AI | Codex, Gemini, Claude Code or another MCP client | OpenAI's own |
| Code | Open, MIT | We found none published |
| Europe | No limit of its own | [Not in Pro](https://help.openai.com/articles/20001745) in the EEA, the UK and Switzerland |
| Systems | Windows 10 and 11 | macOS and Windows |
| How it sees | Names and places of buttons and text, and pictures when needed | Live video of the whole desktop |
| Asks first | Before it deletes. **Not** before it sends or pays | Before some actions, such as sending a message or deleting for good |
| Speed | [Our numbers](docs/benchmarks.md), with date and conditions | ["Over 10×"](https://openai.com/index/meet-skydive/) faster than ChatGPT's older computer use. No time in seconds for one step |

**Where Skydive is better:** it watches live video while it acts, it asks before it sends something, and a large company develops it. If you pay for Pro anyway, try it.

<sub>¹ ChatGPT Business Premium includes it too, and Plus has a short trial until January 2, 2027. The facts about Skydive are from OpenAI's pages, read on December 24, 2026. We have not run Skydive ourselves. Skymitt has no connection to OpenAI.</sub>

## How it works

```mermaid
flowchart TD
    You(["You speak or type"]) --> AI["<b>Your AI</b><br/>Gemini, Codex or Claude Code"]
    AI -->|"one step per line"| Gate{"<b>Safety gate</b><br/>in Rust"}
    Gate -->|"allowed"| Hands["<b>Hands</b><br/>mouse, keys, scripts"]
    Gate -->|"deletes"| Ask(["Asks you first"])
    Gate -->|"password, card"| No["Refused"]
    Ask -->|"yes"| Hands
    Hands --> Eyes["<b>Eyes</b><br/>did it work? what changed?"]
    Eyes -->|"only what changed"| AI
```

1. **It reads names, not only pixels.** Windows tells it the name, kind and place of a button. A picture comes with it when words are not enough, such as in a drawing.
2. **It acts while the AI still writes.** Each step is one line, and it is done as soon as that line is complete.
3. **Every step passes the gate.** Only the gate can create a permission. Code that skips it does not compile.
4. **It looks whether the step worked.** "Something moved" does not count as a success.
5. **The AI gets only what changed.** Less to read, also for small and cheap models.

The details are in **[docs/architecture.md](docs/architecture.md)**.

### Built with

| Part | Technology |
|---|---|
| Language | Rust, edition 2024. One program of about 13 MB, no runtime to install |
| Eyes | Windows UI Automation, and pictures of the window in use |
| Hands | `SendInput`, the clipboard for text, scripts for Adobe programs |
| Cloud and pointer | Direct2D and DirectWrite |
| Window | [egui](https://github.com/emilk/egui) |
| AI | Codex app server, Gemini Live API, [Model Context Protocol](https://modelcontextprotocol.io) |
| Voice | Gemini Live, Deepgram Flux, ElevenLabs |
| Keys | Windows Credential Manager |

## Case study: from 336 to 77 seconds

**The task:** find two facts on Wikipedia, and write four lines about them in Notepad. Codex did it twice, before and after one change in Skymitt.

<p align="center">
  <img src="docs/media/case-study.svg" alt="Bar chart. Typing: 302 seconds of thinking by the AI and 34 seconds of work by Skymitt, 336 in total. Pasting: 66 and 11 seconds, 77 in total." width="760">
</p>

- **What went wrong:** Notepad could not keep up with fast typing and showed "Graydon uuuuuuuuuHoare". The AI saw it, thought for up to a minute, and tried to repair it, again and again.
- **What we changed:** Skymitt now pastes text, checks that it arrived, and gives your clipboard back.
- **What we learned:** nine of ten seconds were the AI thinking, and most of that was about a mistake of the tool. The fastest step is one that needs no second look.

After that, we let Skymitt talk to Codex directly, without the Codex app in between. The wait for the next step fell from 5 to 18 seconds to mostly 1 to 2. All of these are single runs: [numbers and conditions](docs/benchmarks.md#case-study).

## Benchmarks

Measured on a laptop with an Intel i5-8250U and 8 GB of memory.

| What | Result |
|---|---|
| From Ctrl+C to the last input of the agent | median 1.4 to 1.9 ms, worst of 600 tries **3.1 ms** |
| Read a window: Chrome, Notepad, Settings, Explorer | median 71, 93, 125 and 260 ms |
| "23 times 19" in Calculator, with Gemini Live | 6.7 s |
| "When was Alan Turing born?" on Wikipedia, with Gemini Live | 11.8 s |
| "How tall is the Eiffel Tower?" on Wikipedia, with Codex | 16 s |
| Click five circles in a picture, with Gemini Live | all hit, within 6 pixels |
| Draw a house in Paint | Codex: right, after 20 s and 146 s. Gemini Live: **failed** |

For its own test, OpenAI says that Skydive takes [about 2 minutes per task](https://openai.com/index/meet-skydive/) (OSWorld 2.1), and that its older computer use took 11. Those tasks are much longer than ours, so **these numbers cannot be compared**. More, also what failed, is in **[docs/benchmarks.md](docs/benchmarks.md)**.

## Safety and privacy

- **Ctrl+C stops it** while it works. So do the stop button and your own mouse or keyboard.
- **It asks before it deletes.** It does not ask before it sends, pays, installs or closes something.
- **It refuses** password fields, card fields and administrator windows.
- **It has no server and collects nothing.** But what it sees on your screen goes to the AI service that you choose. Many services let you turn off training on your data.
- **The microphone** opens after your click. With `--hands-free` it stays open, but no sound leaves your computer until somebody speaks.
- **These checks are not perfect.** They read names, so a delete button with a misleading name can get past them.

## What it cannot do yet

- Draw well, or play fast games reliably.
- Promise anything about Adobe programs. Scripts for Photoshop, Illustrator, InDesign and After Effects are built, but were never tried with the real programs. Premiere Pro is not supported.
- Promise that every voice service works. Listening with Deepgram and speaking with ElevenLabs were tested only with stand-ins for these services.
- Hear you while your computer plays sound. Click the cloud then.

## Contributing

Issues and pull requests are welcome. After the setup, this makes Rust available in your terminal:

```powershell
. .\dev.ps1
```

Before you send a change:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The [rules for changes](docs/architecture.md#rules-for-changes) keep it safe.

## License

[MIT](LICENSE). Skydive, ChatGPT and Codex are names of OpenAI. Gemini, Claude and all other names belong to their owners too. None of them is connected with Skymitt or recommends it.
