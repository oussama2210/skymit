# Setup

For AI agents that were asked to "set this up", and for people who want to know every step. The short ways to install Skymitt are in the [README](../README.md#install).

Skymitt lets an AI program such as Claude Code or Codex see and use a Windows computer. It is a local MCP server, and it has a window of its own.

## Steps for the agent

1. Tell the person what will happen, and wait for a yes:
   - It downloads Rust from rust-lang.org and builds the program on this computer. That takes some minutes and about 2 GB, all inside the folder `.dev` of this project.
   - It adds `skymitt` to Claude Code and Codex, if they are installed. From then on, these programs can see the screen and use the mouse and keyboard when asked.
   - It adds Skymitt to the Start menu. `-NoShortcut` leaves this out, and `-NoConnect` leaves the AI programs as they are.
2. Run this in the project folder. It needs the internet, and it writes to the settings of Claude Code and Codex, so it may need to run outside your sandbox. Allow at least 15 minutes.

   ```powershell
   powershell -ExecutionPolicy Bypass -File setup.ps1
   ```

3. If it says "Connected: nothing", add the server yourself with the values it prints:
   - Codex, in `~/.codex/config.toml`:

     ```toml
     [mcp_servers.skymitt]
     command = 'C:\full\path\to\.dev\bin\skymitt.exe'
     args = ["mcp"]
     ```

   - Another program: a local (stdio) server with this command and the argument `mcp`.
4. Tell the person that there are two ways to use it now:
   - Open **Skymitt** from the Start menu, choose Gemini or Codex, and press Start. If a key is missing, the window asks for it. Never take a key in the chat.
   - Restart the AI program and say: "Use skymitt to open Calculator and work out 12 times 34."
5. Tell them these five things:
   - **Ctrl+C stops the agent** while it works. The stop button next to the cloud does too.
   - It asks before it deletes something. It does **not** ask before it sends, pays or closes something.
   - The AI program sends what it sees on the screen to its provider. They may be able to turn off training on their data in its settings.
   - Bank and password data are not allowed.
   - It uses the clipboard to write text and gives it back at once. Text, pictures and files come back. Something special from one program, such as a part of a picture or a table, may be lost.

If the setup fails, read the reason it prints. Do not install Visual Studio, do not run it as administrator, and do not turn off a protection of Windows to get around it.

## In a terminal

The window can do all of this too. These commands are for people who prefer a terminal. After the setup, the program is `.dev\bin\skymitt.exe`.

| Command | What it does |
|---|---|
| `skymitt run "<task>"` | Does one task with Codex, through your ChatGPT plan. With `--with gemini`, Gemini does it |
| `skymitt talk` | Click the cloud and speak. Codex does it. With `--with gemini`, Gemini hears you and answers aloud |
| `skymitt talk --hands-free` | Speak without a click |
| `skymitt talk --to claude` | Types what you say into the Claude app and sends it. `--to codex` does the same with the Codex app |
| `skymitt do "open calculator" "type 12*34"` | Does steps that you write, without an AI |
| `skymitt set-key` | Saves your Deepgram key. `set-key gemini` and `set-key elevenlabs` save the others |
| `skymitt snapshot notepad.exe` | Shows what the agent would see. Sends nothing |
| `skymitt mcp` | Used by AI programs. They start it themselves |

Good to know:

- **Keys:** the person types them hidden, in their own terminal or in the window. An agent must never ask for one.
- **Hands-free:** the microphone stays open. Once somebody near the computer speaks, that sentence is sent, also if it was meant for another person. With Gemini, the text of the window in front is sent too. Anyone near it can give orders.
- **Gemini without billing** is free, but allows only a few requests a minute and about 20 a day, and Google may use what it gets to improve its products. See [Google's limits](https://ai.google.dev/gemini-api/docs/rate-limits).
- **One at a time:** only one program can control the computer. Do not start `run` or `talk` while an AI program uses Skymitt.

## Update and remove

- **Update:** `git pull`, then run the setup again. If you used `install.ps1`, run its line again.
- **Remove:**
  1. `claude mcp remove --scope user skymitt` and `codex mcp remove skymitt`, if you connected them. Then close these programs.
  2. Delete Skymitt from the Start menu.
  3. Delete the project folder, or `%LOCALAPPDATA%\Programs\Skymitt` if you used `install.ps1`.
  4. Your choices are in `%APPDATA%\skymitt`. Your keys are in the Windows Credential Manager under `skymitt/`.
