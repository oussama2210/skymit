# Benchmarks

What we measured, and what went wrong. All numbers are from one laptop in December 2026: Intel i5-8250U, 8 GB of memory, Intel UHD 620, one 1366x768 screen, Windows 11.

**Read them with care.** Tasks with an AI are single runs unless a number of runs is given. The AI services change from minute to minute, so these are examples and no averages.

- [Whole tasks](#whole-tasks)
- [Case study](#case-study)
- [Skydive](#skydive)
- [Reading the screen](#reading-the-screen)
- [Stopping](#stopping)
- [Voice](#voice)
- [What did not work](#what-did-not-work)
- [Measure it yourself](#measure-it-yourself)

## Whole tasks

From the start of the command, or from the sentence in a talk, to the end of the answer.

**Gemini Live** (`gemini-live-1`, key without billing, December 24):

| Task | Time | Result |
|---|---|---|
| 23 times 19 in Calculator | 6.7 s | right |
| 17 times 34, asked in French | 11.0 s | right, and in French |
| When was Alan Turing born? On Wikipedia | 11.8 s | right |
| A poem in Notepad | 12.8 s | right |
| A number and a shape in a window without names | 16.2 s | right |
| Three facts from a long page | 18 to 20 s | right. Most of the time is for saying them |
| Click five circles in a picture | 6.3 s | all hit, within 6 pixels |
| Draw a house in Paint | | **failed** |

The first step came about 0.5 s after the question.

**Codex** (`gpt-6-luna`, effort `low`, December 22 and 23):

| Task | Time | Result |
|---|---|---|
| 48 times 12 in Calculator, in a talk | 2 to 3 s | right |
| 412 divided by 16 in Calculator | 10 s | right |
| How tall is the Eiffel Tower? On Wikipedia | 16 s | right |
| Who manages .museum? Three pages and a search | 42 s | right |
| Draw a red circle with a blue square inside | 20 and 22 s | right |
| Draw a house with a red roof and a blue door | 146 s | right, after it corrected two mistakes |
| In which year did Rust first appear? On an open page | 18.3 s | **wrong**. Right twice in a new talk, in 9.5 and 12.5 s |

## Case study

Find two facts on Wikipedia, and write four lines about them in Notepad. Codex app with GPT-6 Luna, set to "Extra High", December 22, one run each.

| | Typing | Pasting |
|---|---|---|
| Codex thinks | 302 s | 66 s |
| Skymitt works | 34 s | 11 s |
| **Whole task** | **336 s** | **77 s** |

The web part took about 20 s of the first run. Almost all other time came after Notepad had shown wrong text, because it could not keep up with the typing. Slower typing and real keys did not solve it. Pasting did.

Two more changes came after this:

**Codex directly, without the Codex app in between.** Skymitt starts the Codex program itself, switches its tools off, and does each line while the next one is written.

| | In the Codex app | Directly |
|---|---|---|
| Wait before the next step | 5 to 18 s | mostly 1 to 2 s, sometimes 5 to 10 s |
| What Codex adds to each question | 3,900 tokens | 330 tokens |

**Only what changed.** We replayed 20 looks at the screen from a recorded task:

| | Whole window | Only changes |
|---|---|---|
| All 20 looks | 49,849 characters | 23,134 |
| The 11 looks where only a part changed | 31,165 characters | 3,394 |

## Skydive

We have not run Skydive, so there is **no direct comparison**. This is what OpenAI publishes (read on December 24, 2026):

| What | OpenAI's number |
|---|---|
| Seeing something new and clicking on it | [17× faster](https://openai.com/index/meet-skydive/), or 26× in its fastest setting, than the same model with ChatGPT's older computer use. No time in seconds |
| One task of OSWorld 2.1 | [About 2 minutes](https://openai.com/index/meet-skydive/), and 11 minutes before |
| How many of these tasks were right | "Similar" to the same model before. No number |
| Price | ChatGPT Pro, [from $100 a month](https://chatgpt.com/pricing/) |
| Time per week on that plan | [About 5 hours](https://openai.com/index/meet-skydive/) |

OSWorld tasks take a person much longer than ours, so 2 minutes there and 12 seconds here say nothing about who is faster. If you have both, we would like to see your numbers for the same tasks: please open an issue.

## Reading the screen

From the request to the finished list, 50 reads each, December 20:

| App | Elements | First read | Median | Slowest |
|---|---|---|---|---|
| Chrome, small page | 75 | 148 ms | 71 ms | 140 ms |
| Notepad | 22 | 160 ms | 93 ms | 128 ms |
| Settings | 45 | 307 ms | 125 ms | 182 ms |
| Explorer, folder with 12 files | 115 | 340 ms | 260 ms | 479 ms |

- A picture of a window together with the list took 265 ms.
- On battery, the same laptop is up to four times slower.
- An app that hung for 7 seconds held Skymitt up for 448 ms at most.

## Stopping

From Ctrl+C to the last input of the agent, with simulated key presses, December 20:

| Condition | Median | Slowest |
|---|---|---|
| Quiet computer, 3 × 100 tries | 1.6 to 1.9 ms | **3.1 ms** |
| All processor cores busy, 3 × 100 tries | 1.4 to 1.5 ms | 2.2 ms |
| On battery, 100 tries | 2.4 ms | 12.0 ms |

A reflex (`react`) answered a change on the screen after 60 ms, in one run.

## Voice

With recordings of computer voices, mixed with noise, December 23:

| What | Result |
|---|---|
| Notice 24 sentences, from very quiet to loud | 23 noticed, after 0.2 to 0.6 s |
| Hiss, hum, a door, a beep, fast typing | none taken for a voice |
| One minute in a quiet room, with a real microphone | opened 0 times |
| Is it meant for me? 4 orders and 4 other sentences, with Codex | 8 of 8 right, in 0.9 to 3.2 s |
| Processor while it waits | 0.3 to 4 % of one core, 42 MB |

Deepgram and ElevenLabs were tested only with stand-ins on the same computer.

## What did not work

- **Drawing.** Gemini Live drew over the tools of Paint and got lost in a menu. Codex does it, but sometimes changes things that it should not touch.
- **Silence from the AI.** Codex sometimes gave no word for 10 to 40 s. Skymitt now starts a new conversation after 5 s.
- **Going on for ever.** Small models sometimes repeat a step again and again. Once, "add 100 to that" was typed about 65 times. Rust now refuses that.
- **Limits.** A Gemini key without billing was used up after about 20 conversations in a day.
- **Adobe.** Codex wrote a right script for a stand-in of After Effects after 27 s. A second task was not finished in 70 s. No real Adobe program was tried.

## Measure it yourself

```powershell
skymitt snapshot explorer.exe --counts --repeat 50
```

This reads a window 50 times. `--counts` hides all names and text.

```powershell
cargo test -p skymitt-platform-win --lib -- --ignored --test-threads=1 --nocapture
```

This measures stopping, clicking and typing. It presses real keys and moves the mouse, so leave the computer alone while it runs.
