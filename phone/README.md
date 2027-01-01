<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../docs/brand/skymitt-logo-dark.svg">
    <img src="../docs/brand/skymitt-logo.svg" alt="Skymitt" width="300">
  </picture>
</p>

<h2 align="center">Say it. Your phone does it.</h2>

<p align="center">
  Skymitt is a free, open-source helping hand for your phone.<br>
  It hears you, reads the screen, taps and types in the apps you have, and tells you when it is done.
</p>

<p align="center">
  <a href="https://github.com/oussama2210/skymit/releases/latest"><img src="https://img.shields.io/github/v/release/oussama2210/skymit?label=release&color=1787e8" alt="Latest release"></a>
  <a href="https://github.com/oussama2210/skymit/actions/workflows/phone.yml"><img src="https://github.com/oussama2210/skymit/actions/workflows/phone.yml/badge.svg?branch=main" alt="Phone builds"></a>
  <a href="#install-on-android"><img src="https://img.shields.io/badge/Android-13%20and%20newer-1787e8?logo=android&logoColor=white" alt="Android 13 and newer"></a>
  <a href="#install-on-an-iphone"><img src="https://img.shields.io/badge/iPhone-experimental-7f939d?logo=apple&logoColor=white" alt="iPhone: experimental"></a>
  <a href="../LICENSE"><img src="https://img.shields.io/badge/license-MIT-1787e8" alt="License: MIT"></a>
</p>

<p align="center">
  <a href="../docs/media/phone-video.mp4?raw=true"><img src="../docs/media/phone-preview.gif" alt="Skymitt sets a timer and answers a message on a phone while the hands of the user are busy" width="820"></a>
  <br>
  <a href="../docs/media/phone-video.mp4?raw=true"><b>▶ Get the video of the phone version</b></a> (1:10, with sound, 9 MB)
  <br>
  <sub>The app and the other apps are real, on a virtual phone. The answers of the AI were written before, the people are from stock videos, and the voices are AI. <a href="../docs/media/phone-sources.md">What is real, and sources</a></sub>
</p>

<p align="center">
  <a href="#install-on-android">Android</a> ·
  <a href="#settings-for-your-phone-brand">Samsung, Xiaomi, Vivo and more</a> ·
  <a href="#install-on-an-iphone">iPhone</a> ·
  <a href="#use-it">Use it</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#tech-stack">Tech stack</a> ·
  <a href="#safety-and-privacy">Safety</a> ·
  <a href="#skymitt-on-your-pc">For your PC</a>
</p>

> **Early version.** It can make mistakes, and it does not ask before it sends or pays. Watch what it does. We tried it on a virtual phone with Android 13, and an earlier build on a Samsung Galaxy A22.

## What it does

<table>
  <tr>
    <td width="25%"><img src="../docs/media/phone-setup.jpg" alt="The second of three setup steps: let it hear you"></td>
    <td width="25%"><img src="../docs/media/phone-listens.jpg" alt="The cloud listens on top of a chat. It shows the words: Tell Sam dinner is at eight. No, make it nine!"></td>
    <td width="25%"><img src="../docs/media/phone-asks.jpg" alt="A card asks: This may delete something. Are you sure? The buttons are No, and Yes, do it"></td>
    <td width="25%"><img src="../docs/media/phone-again.jpg" alt="The start page shows the steps of a finished task, and a kept task to do again"></td>
  </tr>
  <tr>
    <td align="center"><b>Three steps</b><br>to set it up</td>
    <td align="center"><b>Change your mind</b><br>while it works</td>
    <td align="center"><b>It asks</b><br>before it deletes</td>
    <td align="center"><b>Do it again</b><br>without the AI</td>
  </tr>
</table>

- **Works in the apps you have.** It opens them, taps, holds, types, scrolls and swipes, and it opens web pages. It has general tools, not a script for each app.
- **Talks with you.** The talk stays open until you end it. Say "no, the other one" while it works. Or let it stay quiet: it hears one wish, does it, and only says when it is done.
- **You can type instead.** Write your wish in the app.
- **Shows what it does.** A cloud at the top of the screen shows your words, every step, and the answer. A dart flies to each place before it taps.
- **Does it for you, or shows you where.** In the second mode it only points, and you tap. That is good for learning a new phone.
- **Does a task again without the AI.** Keep a task that worked. The next time it runs at once and without your key. If the app looks different that day, the AI goes on from there.
- **Checks every step.** After each tap it looks whether that worked, and tries another way if not.
- **Stops at once.** Tap the red button or the cloud, say "stop", or press volume down twice. Locking the phone and a call stop it too.
- **Speaks your language.** The app is in English and French, and Gemini understands many more.

<p align="center">
  <img src="../docs/media/phone-cloud.png" alt="Six states of the cloud: listening, thinking, tapping, waiting for you, speaking, and holding back while something plays" width="820">
  <br>
  <sub>The cloud, drawn from the code of the app.</sub>
</p>

| | Android | iPhone |
|---|---|---|
| Talk with it | yes | built, never tried on a real iPhone |
| Read the screen, tap and type in other apps | yes | no: iOS has no official way for an app to do that |
| Show you where to tap | yes | no |
| Open web pages | yes | only while Skymitt is open |
| Do a kept task again without the AI | yes | no |

## Install on Android

You need Android 13 or newer, a phone with a 64-bit ARM processor, which nearly all of them have, and a [Gemini key](https://aistudio.google.com/apikey).

### 1. Get the app

Download **[skymitt-android.apk](https://github.com/oussama2210/skymit/releases/latest/download/skymitt-android.apk)** from the [latest release](https://github.com/oussama2210/skymit/releases/latest), and put it on the phone in one of these two ways.

**With a cable. This is the safe bet.** You need a computer, but no Android Studio:

1. Turn on USB debugging: **Settings → About phone**, tap **Build number** seven times, then open **Developer options** and turn on **USB debugging** ([Google's guide](https://developer.android.com/studio/debug/dev-options)).
2. Get Google's [platform tools](https://developer.android.com/tools/releases/platform-tools). On Windows, one line does it:

   ```powershell
   winget install Google.PlatformTools
   ```

3. Connect the phone, allow the computer on its screen, and run this in the folder with the file:

   ```sh
   adb install -r skymitt-android.apk
   ```

**On the phone alone.** Open the download link in its browser, tap the file, and allow the browser to install apps. This often fails: Google Play Protect [blocks apps with accessibility access](https://developers.google.com/android/play-protect/warning-dev-guidance) that come from a browser, a messenger or a file manager. Our Samsung only said "App not installed". Then use the cable.

<sub>From 2027, Android [shows more steps](https://developer.android.com/developer-verification) for apps from developers that Google has not verified, in all countries. The cable [keeps working](https://developer.android.com/developer-verification/guides/faq) without them.</sub>

### 2. Let it see and tap

Open Skymitt and follow its first step to the accessibility settings. Where the switch is depends on [your phone brand](#settings-for-your-phone-brand).

**Is the switch grey, or does it say "Restricted setting"?** Android protects you from apps that do not come from a store. [Google describes the way](https://support.google.com/android/answer/12623953):

1. Try to turn the switch on once. On many phones, step 3 is only possible after that.
2. Open **Settings → Apps → Skymitt**.
3. Tap **⋮** at the top, then **Allow restricted settings**.
4. Go back and turn the switch on.

Do this only for apps that you trust. This right lets an app read the screen and tap for you, and Google advises against it for apps that you do not know.

### 3. Let it hear you, and add your key

Skymitt asks Google whether the key works, and keeps it encrypted on the phone. Then tap the cloud and talk.

### Updates, and is the file really ours?

To update, install the new file over the old one. Your settings stay.

The app is signed with a public test key, so Android itself cannot tell a fake Skymitt from ours. Take it only from our release page. With [GitHub's program](https://cli.github.com) you can check that it was built there from this code:

```sh
gh attestation verify skymitt-android.apk --repo oussama2210/skymit
```

## Settings for your phone brand

Every brand puts the switch in a different place. Some also close apps in the background to save battery, and then the cloud disappears.

| Brand | Turn it on: **Settings →** | Keep it running |
|---|---|---|
| **Samsung** ✓ | Accessibility → Installed apps → Skymitt | Battery → Background usage limits: turn off **Put unused apps to sleep**, and add Skymitt to **Never sleeping apps** ([more](https://dontkillmyapp.com/samsung)) |
| **Xiaomi, Redmi, POCO** | Additional settings → Accessibility → Downloaded apps → Skymitt | Apps → Skymitt → App permissions → **Background autostart**. In the Security app: Battery → App battery saver → Skymitt → **No restrictions** ([more](https://dontkillmyapp.com/xiaomi)) |
| **Vivo, iQOO** | Shortcut and accessibility → Accessibility → Downloaded services → Skymitt | More settings → Applications → **Autostart**. Battery → **Background power consumption management**: allow Skymitt ([more](https://dontkillmyapp.com/vivo)) |
| **Oppo** | Additional settings → Accessibility → Downloaded apps → Skymitt | App info → **Allow auto start-up**. App info → Battery usage → **Run in background** ([more](https://dontkillmyapp.com/oppo)) |
| **Realme** | Additional settings → Accessibility → More → Skymitt | Battery → Power saving settings → App battery management → Skymitt: allow **auto-launch** and **background activity** ([more](https://dontkillmyapp.com/realme)) |
| **OnePlus** | Accessibility → Downloaded apps → Skymitt | Battery → Battery optimization → Skymitt → **Don't optimize**. Then lock it in the recent apps, because the phone may undo this ([more](https://dontkillmyapp.com/oneplus)) |
| **Huawei** | Accessibility features → Accessibility → Installed services → Skymitt | Battery → App launch → Skymitt → **Manage manually**, and turn everything on ([more](https://dontkillmyapp.com/huawei)) |
| **Honor** | Accessibility features → Accessibility → Downloaded services → Skymitt | We found no good source. Look for **App launch**, as on Huawei |
| **Motorola** | Accessibility → Downloaded apps → Skymitt | Apps → Skymitt → App battery usage → **Unrestricted** ([more](https://dontkillmyapp.com/motorola)) |
| **Pixel, Nothing and others** | Accessibility → Downloaded apps → Skymitt | Apps → Skymitt → App battery usage → **Unrestricted** |

**It still closes?** Open the recent apps and lock Skymitt there. On many phones you hold its icon or pull it down, and tap the lock.

<sub>✓ We tried only the Samsung switch, on a Galaxy A22 with One UI 5.1. The other places are from [codeKK](https://j.codekk.com/developer-tools/open-accessibility-service) and [Don't kill my app](https://dontkillmyapp.com), read on December 30, 2026. The names change with the version of the phone. If yours is different, please [tell us](https://github.com/oussama2210/skymit/issues).</sub>

## Install on an iPhone

> **Experimental.** GitHub builds the app and opens it in Apple's simulator. Nobody has tried it on a real iPhone yet. It can talk with you and open web pages. It cannot tap in other apps, because iOS has no official way for that.

Apple lets you put an app on your own iPhone without the App Store if you sign it with your Apple Account. With a free account it works [for 7 days](https://developer.apple.com/support/compare-memberships/), then you do it again, and only 3 such apps fit on one iPhone.

### From Windows or a Mac, without Xcode

1. Download **[skymitt-iphone-unsigned.ipa](https://github.com/oussama2210/skymit/releases/latest/download/skymitt-iphone-unsigned.ipa)** from the [latest release](https://github.com/oussama2210/skymit/releases/latest).
2. Install a program that signs it with your Apple Account. Both are free, and neither is ours:
   - **[Sideloadly](https://sideloadly.io)**: connect the iPhone, drop the file into the window, enter your Apple Account, press Start.
   - **[AltStore](https://faq.altstore.io/altstore-classic/how-to-install-altstore-windows)**: it installs itself on the iPhone. Open the file there under **My Apps → +**. It can renew the 7 days by itself while your computer is near.
3. On the iPhone, trust yourself as a developer under **Settings → General → VPN & Device Management**.
4. Turn on **Settings → Privacy & Security → Developer Mode**. The phone restarts and asks once more ([Apple's guide](https://developer.apple.com/documentation/xcode/enabling-developer-mode-on-a-device)).

These programs ask for the password of your Apple Account. If you do not want to give it to them, use a second account or the next way.

### With a Mac and Xcode

You need [CocoaPods](https://cocoapods.org), Node 22.13 or newer, and an iPhone with iOS 16.4 or newer.

```sh
git clone https://github.com/oussama2210/skymit
cd skymit/phone
npm install
npx expo prebuild --platform ios
open ios/Skymitt.xcworkspace
```

In Xcode, choose the target Skymitt, then your team under **Signing & Capabilities**, and change the bundle identifier to one of your own, such as `com.yourname.skymitt`. Turn on Developer Mode as above, set the build configuration to Release, choose your iPhone, and press Run.

## Use it

1. **Tap the cloud** at the top of the screen, and talk. Or type your wish in the app.
2. **Go on talking.** It listens until you end the talk.
3. **End it** with ✕, with "goodbye", or with volume down twice.

Things to try: *"Set an alarm for 7."* · *"Turn on Bluetooth."* · *"Open the camera."* · *"What is on my screen?"*

| You want to | Do this |
|---|---|
| Stop the task, but go on talking | Tap the red button or the cloud, or say "stop" |
| Stop everything | Volume down twice, or lock the phone. A call does it too |
| Interrupt it while it speaks | Tap the cloud. It cannot hear you while it speaks |
| Talk while music or a video plays | Tap the cloud. It does not listen to what other apps play |
| Do the same task again | Tap **Keep it** after the task, and next time **Do it again** |

After five minutes of silence it closes the microphone and tells you.

## Architecture

The screens are made with React Native. Everything that hears, sees and taps is native, because it must work while other apps are in front.

```mermaid
flowchart TD
    You(["You talk or type"]) --> Talk["<b>Talk</b><br/>microphone and voice"]
    Talk <-->|"sound both ways"| AI["<b>Gemini Live</b><br/>with your own key"]
    AI -->|"one step per line"| Gate{"<b>Safety gate</b><br/>Kotlin"}
    Kept["<b>Kept tasks</b><br/>without AI"] --> Gate
    Gate -->|"allowed"| Hands["<b>Hands</b><br/>tap, type, scroll"]
    Gate -->|"deletes"| Ask(["Asks you first"])
    Gate -->|"password, card"| No["Refused"]
    Ask -->|"yes"| Hands
    Hands --> Eyes["<b>Eyes</b><br/>did it work? what changed?"]
    Eyes -->|"only what changed"| AI
```

**One step, from start to end:** the AI writes `tap Save`. `Step` reads it, `Gate` decides, `Hands` does it, and `Check` looks at what happened. Only the gate can make a permission. It works once, for five seconds, and only until you stop.

### Who does what

| Part | Job | It never |
|---|---|---|
| `src/` | The screens: setup, talk, kept tasks, settings | sees your key, your screen or your voice |
| `core/` | Reads the steps, decides, checks the result | touches Android, so it can be tested on a computer |
| `safety/` | Knows the words for deleting, stop, yes and no, and hides secrets | asks the AI |
| `eyes/` | Lists what is on the screen, with numbers. A picture only when the AI asks for it | passes on what is in a password field |
| `hands/` | Taps, types, scrolls, swipes, opens apps | acts without a permission from the gate |
| `live/` | The connection to Gemini, the microphone and the voice | sends what Skymitt itself says |
| `loop/` | Joins all of them and keeps the talk going | goes on after a stop |
| `over/` | The cloud, the dart and the question on top of other apps | makes the work wait for an animation |

### What is where

```text
phone/
├── src/              screens in React Native, English and French
├── modules/agent/
│   ├── android/      the Kotlin part, with its tests
│   ├── ios/          the Swift part, with its tests
│   └── src/          the small bridge between the screens and the native part
├── shared/           word lists and test cases, the same for both phones
├── plugins/          our changes to the generated projects
└── assets/           icon and cloud
```

`android/` and `ios/` in `phone/` are generated by Expo, so they are not in the repository.

## Tech stack

| Part | Android | iPhone |
|---|---|---|
| Screens | React Native 0.88, Expo SDK 58, React 19, TypeScript 6 | the same |
| Native part | Kotlin with coroutines, as an Expo module | Swift, as an Expo module |
| AI and voice | Gemini Live (`gemini-live-1`) over a WebSocket with OkHttp | the same, with `URLSession` |
| Sound | `AudioRecord` and `AudioTrack` | `AVAudioEngine` |
| Eyes and hands | `AccessibilityService`: the names on the screen, touches, and pictures | not possible |
| Cloud and dart | Our own drawing with Android's Canvas | not there yet |
| Glass | Our own drawing | [`@callstack/liquid-glass`](https://github.com/callstack/liquid-glass) on iOS 26, else our own |
| Key | Android Keystore, AES-GCM with 256 bits | Keychain |
| Tests | JUnit, with a pretend Gemini server | XCTest |

No analytics, no server of our own, and no AI model on the phone.

## Safety and privacy

- **It types no passwords, PINs, codes or bank cards.** It also does not answer when Android asks for a permission. You do that yourself.
- **It asks before it deletes.** It knows that by the name, in English and French. A delete button without a name, or a swipe that deletes, can get past it.
- **It does not ask before it sends or pays.**
- **What leaves the phone:** your voice, the names on the screen, and sometimes a picture go to Google, with your own key. Passwords, codes and card numbers that it notices are left out, but it cannot notice everything.
- **With a free key**, people at Google [may read what is sent](https://ai.google.dev/gemini-api/terms). For every day, a paid key is better.
- **The microphone** opens only after your tap. The cloud and a notice always show it.
- **A kept task** stays on the phone, with the text that it typed.

## Build it

You need Node 22.13 or newer, Java 17, and the Android SDK with platform 36, build tools 36.0.0, NDK 29.0.13113456 and CMake 3.22.1. The Expo libraries are built from their source, because the ready-made ones ask for platform 37. The first build took 9 to 19 minutes on a laptop with 8 GB of memory.

```sh
git clone https://github.com/oussama2210/skymit
cd skymit/phone
npm install
npx expo prebuild --platform android
cd android
./gradlew :agent:testDebugUnitTest   # the rules
./gradlew assembleRelease            # app/build/outputs/apk/release
```

GitHub does the same for [each change](../.github/workflows/phone.yml) and for each release.

The app is signed with a public test key. To use your own, put `skymitt.p12` (with the alias `skymitt`) and `password.txt` into a folder outside the repository, and set `SKYMITT_SIGNING` to that folder.

Before you send a change, run `npm run check` in `phone/` and the tests above.

## Skymitt on your PC

Skymitt began as a helping hand for Windows. It works with Codex, Gemini, Claude Code and other AI programs, and it follows the same rule: every step passes a gate first.

<p align="center">
  <a href="../docs/media/launch-video.mp4?raw=true"><img src="../docs/media/launch-preview.gif" alt="Skymitt on Windows finds an email, fixes a button in code and cuts a video" width="720"></a>
  <br>
  <a href="../docs/media/launch-video.mp4?raw=true"><b>▶ Get the launch video of the PC version</b></a> (1:20, with sound, 9 MB)
  <br>
  <sub>The apps and results are real. A script did the steps for the video, and they are shortened. The voices are AI. <a href="../docs/media/sources.md">Sources</a></sub>
</p>

| | Windows | Android | iPhone |
|---|---|---|---|
| State | early version | early version | experimental |
| AI | Codex, Gemini, Claude Code or another MCP client | Gemini | Gemini |
| Works in other apps | yes | yes | no |
| Asks before it deletes | yes | yes | does not apply |
| Made with | Rust | Kotlin and React Native | Swift and React Native |

**[Get Skymitt for Windows](../README.md#install)** · [How it works there](../docs/architecture.md)

## What it cannot do yet

- Work with another AI than Gemini.
- Hear you while it speaks itself.
- Tap in other apps on an iPhone.
- Come from a store. Google Play [does not allow](https://support.google.com/googleplay/android-developer/answer/10964491) apps that plan and tap by themselves.

## License

[MIT](../LICENSE). Android and Gemini are names of Google, and iPhone and Xcode are names of Apple. All other names belong to their owners too. None of them is connected with Skymitt or recommends it.
