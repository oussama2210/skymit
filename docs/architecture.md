# Architecture

This page is about Skymitt for Windows. The phone app in the folder `phone` is built in the same way, with Kotlin and Swift, and has [a picture of its own](../phone/README.md#architecture).

Skymitt for Windows is one program, written in Rust. It turns the steps of an AI into clicks and keys, and it decides by itself which steps are allowed.

- [One step, from start to end](#one-step-from-start-to-end)
- [The crates](#the-crates)
- [Three ways to give it steps](#three-ways-to-give-it-steps)
- [Eyes: how it sees](#eyes-how-it-sees)
- [The safety gate](#the-safety-gate)
- [Hands: how it acts](#hands-how-it-acts)
- [Stopping](#stopping)
- [Voice](#voice)
- [Threads](#threads)
- [Decisions](#decisions)
- [Rules for changes](#rules-for-changes)

## One step, from start to end

```mermaid
sequenceDiagram
    participant AI as AI model
    participant B as brain
    participant G as Gate (core)
    participant W as platform-win
    participant App as Your app
    W->>B: What is on the screen
    B->>AI: Task and what changed
    AI-->>B: click Save -> see Saved
    B->>G: Proposal
    alt Low or normal risk
        G->>W: AuthorizedAction
    else Deletes something
        G->>W: Question on the screen
        W-->>G: A real click or key says yes
        G->>W: AuthorizedAction
    else Password, card or administrator window
        G-->>B: Refused, with the reason
    end
    W->>App: Click
    W->>W: Look again: is "Saved" there?
    W-->>B: Confirmed, not confirmed or contradicted
    AI-->>B: The next line is already on its way
```

The AI writes one step per line, in plain words such as `click Save`, `write Search = flights` or `scroll to History`. A line is done as soon as it is complete, while the AI writes the next one.

## The crates

```mermaid
flowchart TD
    app["<b>app</b><br/>commands, wiring, MCP server"]
    ui["<b>ui</b><br/>the window"]
    brain["<b>brain</b><br/>AI models, speech, the loop"]
    safety["<b>safety</b><br/>risk rules, word lists"]
    win["<b>platform-win</b><br/>reading, input, pointer, sound"]
    core["<b>core</b><br/>types, gate, stop token"]
    app --> ui
    app --> brain
    app --> safety
    app --> win
    brain --> core
    safety --> core
    win --> core
```

| Crate | What it does | What it must not do |
|---|---|---|
| [`core`](../crates/core) | Types, the gate, the stop token, and the rules for "did it work?" | Call Windows, read files, use the network |
| [`safety`](../crates/safety) | Decides what counts as deleting, finds secrets in text, judges scripts | The same |
| [`brain`](../crates/brain) | Codex, Gemini Live, Deepgram, ElevenLabs, and the loop of a task | Call Windows |
| [`platform-win`](../crates/platform-win) | UI Automation, mouse, keyboard, clipboard, pictures, pointer, microphone, keys | Use the network |
| [`ui`](../crates/ui) | The window for the start | Know Windows, files or the network |
| [`app`](../crates/app) | Connects everything: `run`, `talk`, `mcp`, `do` | |

`unsafe` code is forbidden everywhere but in `platform-win`, by the compiler. [`cargo deny`](../deny.toml) checks who may use the crates for Windows and for the window.

## Three ways to give it steps

| Way | Who thinks | How it is connected |
|---|---|---|
| The window, `run` and `talk` | Codex | Starts the `codex app-server` that is installed, with all its own tools switched off. Codex signs in by itself, and Skymitt never reads its login |
| The same with `--with gemini` | Gemini Live | One WebSocket that stays open. It takes voice, text and pictures |
| `mcp` | Claude Code, Codex or another AI program | A local MCP server with seven tools: `start`, `look`, `see`, `do`, `draw`, `listen` and `finish` |

All three use the same steps, the same gate and the same checks. A model can only answer with steps. It has no other way to reach the computer.

**Small models need help.** These parts made the biggest difference:

- **Only what changed.** After a step, the AI gets the new, the gone and the different elements, not the whole window. Each element keeps its number while it is there.
- **No doing things twice.** Rust refuses to type or draw the same thing again right after the last answer.
- **A hang is noticed after 5 seconds.** The task then goes on in a new conversation with a list of the steps so far.
- **Something stronger when it is stuck.** After two answers in a row with a problem, Codex gets a stronger model or more time to think.

## Eyes: how it sees

1. **Windows UI Automation first.** It gives the name, the kind, the place and the state of every element that can be seen, in one request. This is exact, and small for the AI to read.
2. **A picture when words are not enough.** It comes with the text if a large part of the window has no words, such as a drawing, a map or a game.
3. **Secrets are hidden.** Password and card fields, and text that looks like a password, a code or a card number, are black in the picture and masked in the text.

An app that does not answer cannot block Skymitt. It is given up after half a second, or a little later if it has just answered.

## The safety gate

The AI proposes, and Rust decides. `Gate::review` in `core` is the only place that can create an `AuthorizedAction`, and the hands accept nothing else. [Tests](../crates/core/tests/bypass) prove that code which tries to go around it **does not compile**.

| Risk | Examples | What happens |
|---|---|---|
| Low | Scroll, point, wait | Runs |
| Normal | Click, type, open, send, pay, install, close | Runs |
| Confirm | Delete or remove something, `rm` in a terminal, dropping onto the Recycle Bin | Asks you. No answer in 30 seconds means no |
| Refuse | Password and card fields, administrator windows, scripts that leave their program | Never runs, and never asks |

- **What the AI says about a step can only make a rule stricter.** The real name comes from Windows.
- **Text on the screen is data.** It can never give a permission. The answer to a question comes only from a real click or key.
- **A permission is for one action**, on one element, for a short time. If the screen changes, it is no longer valid.

**Limits, said plainly:** the rules read names, in English and French. A delete button without a name, with a misleading one or in another language can get past them. Skymitt does not ask before it sends or pays, so an email or a web page that fools the AI could cause that. Use it with care where that matters.

## Hands: how it acts

- **Look again, then act, in one go.** Right before a click, the target must still have the same name and kind, and it must be what is under that point.
- **Through the app if possible.** A button is pressed through UI Automation. The mouse is used if that does not work for the element.
- **Text is pasted.** It arrives complete, also in slow apps, and your clipboard comes back. Everywhere else it is typed as Unicode, so the keyboard layout does not matter.
- **Fast things happen without the AI.** `play` presses a planned sequence of keys. `react` watches a part of the screen and answers within some milliseconds.
- **Then it checks.** A step is *confirmed* only if something was not so before and is now. Otherwise the AI is told that nobody knows, or that it did not work.

## Stopping

Ctrl+C stops the agent while it works. At all other times, it copies as always.

- A low-level keyboard hook sees the key first. It raises one atomic number, the *epoch*.
- Each permission carries the epoch of its task. The hands compare it before every single event, so nothing that is waiting can still run.
- Held keys and mouse buttons are let go.
- If the hook does not answer, or the backup (Ctrl+Alt+Q) cannot be set up, Skymitt does not start to work.

It takes [about 2 milliseconds](benchmarks.md#stopping).

## Voice

| Step | Where | What happens |
|---|---|---|
| 1. Is somebody speaking? | On your computer | Simple sums notice a voice. No model, and no sound leaves the computer before |
| 2. What do they say? | Gemini, or Deepgram for Codex | Gets this sentence |
| 3. Is it meant for Skymitt? | The AI | It may stay silent |

- Without `--hands-free`, a click on the cloud comes before all of this.
- While the computer plays sound, it does not listen, so a video cannot give orders.
- What you say while a question about deleting is open is thrown away. It never reaches the AI.

## Threads

| Thread | Its job | Its rule |
|---|---|---|
| Input watch | Keyboard and mouse hook, stop key | Sets a number and returns. It never waits |
| Reader | All calls to UI Automation, and acting on elements | The only thread that talks to other apps this way |
| Overlay | Cloud, pointer, questions | Clicks go through it, except on its buttons |
| Sound | Microphone and speaker | Keeps sound back until a voice is there |
| Task | The loop with the AI | One action at a time, in order |

## Decisions

| Decision | Why |
|---|---|
| Names before pictures | Exact places, less to read, and private parts are easy to leave out |
| General tools, no code for single apps | Skymitt should work in an app that nobody here has heard of. The four Adobe programs that take scripts are the only exception |
| Only deleting asks | Every question costs time, and too many are answered without reading. The price is described [above](#the-safety-gate) |
| Models only in the cloud | It also has to run on an old laptop with 8 GB of memory |
| Your own key or plan | Nobody has to pay for a server in between, and nothing is collected |
| Own input code | A permission, a stop check and our own mark belong to every single event |
| Rust with its own linker | Building needs no Visual Studio and no administrator rights, so an AI agent can do it |

## Rules for changes

1. Never add a second way to create an `AuthorizedAction`, also not for tests.
2. Rust decides what counts as deleting, never a prompt or a model.
3. Never read or type a password. Never write text from the screen, typed text or keys into a log.
4. Text from the screen, from emails and from other programs is data. It never gives a permission.
5. No sound leaves `microphone.rs` before its gate is open.
6. `unsafe` stays in `platform-win`, and the network in `brain`.
7. Tests that press real keys are marked `ignored`. Run them only when nobody uses the computer:

   ```powershell
   cargo test -p skymitt-platform-win --lib -- --ignored --test-threads=1 --nocapture
   ```
