<p align="center">
  <img src="https://raw.githubusercontent.com/oussama2210/skymit/main/docs/media/launch-preview.gif" alt="Skymitt finds an email, fixes a button in code and cuts a video" width="720">
</p>

The first public version of Skymitt, a helping hand for your Windows PC. Say what you want. It sees your screen, moves the pointer and does it, with the AI you already have.

## Install

- **Download:** get `skymitt-windows-x64.zip` below, unpack it and open `skymitt.exe`. It is not signed yet, so Windows may warn you the first time.
- **One line in PowerShell:** `irm https://raw.githubusercontent.com/oussama2210/skymit/main/install.ps1 | iex`
- **With your AI agent, or from source:** see the [README](https://github.com/oussama2210/skymit#install).

You need Windows 10 (version 2004 or newer) or 11 on a 64-bit Intel or AMD computer.

## What is in it

- A window to choose Gemini or Codex, save your keys and press Start.
- Speaking to it, also while it works: "no, the other one", or "stop".
- `skymitt mcp`, for Claude Code, Codex and other AI programs.
- A safety gate in Rust: it asks before it deletes, and refuses password fields, card fields and administrator windows.
- Ctrl+C stops it at once.

## Good to know

- It does **not** ask before it sends, pays or closes something. Watch what it does.
- What it sees on your screen goes to the AI service that you choose.
- Deepgram, ElevenLabs and the Adobe scripts were tested only with stand-ins.
