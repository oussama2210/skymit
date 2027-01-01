<p align="center">
  <img src="https://raw.githubusercontent.com/oussama2210/skymit/main/docs/media/phone-preview.gif" alt="Skymitt sets a timer and answers a message on a phone while the hands of the user are busy" width="720">
</p>

Skymitt comes to your phone. Say what you want. It reads the screen, taps and types in the apps you have, and tells you when it is done.

## Install

| | Download | Then |
|---|---|---|
| **Windows** 10 and 11 | `skymitt-windows-x64.zip` | unpack it and open `skymitt.exe`, or use [one line in PowerShell](https://github.com/oussama2210/skymit#windows) |
| **Android** 13 and newer | `skymitt-android.apk` | `adb install -r skymitt-android.apk`, then [the settings for your brand](https://github.com/oussama2210/skymit/blob/main/phone/README.md#settings-for-your-phone-brand) |
| **iPhone**, experimental | `skymitt-iphone-unsigned.ipa` | [sign it with your own Apple Account](https://github.com/oussama2210/skymit/blob/main/phone/README.md#install-on-an-iphone) |

## New

- **The Android app.** It talks with you, works in other apps, or only shows you where to tap. Keep a task that worked, and the next time it runs without the AI.
- **A first iPhone app.** It talks with you and opens web pages. It cannot tap in other apps, because iOS has no official way for that.
- **One release for all.** GitHub builds Windows, Android and iPhone from the same code.

The Windows program works as in 0.1.0.

## Good to know

- It does **not** ask before it sends, pays or closes something. Watch what it does.
- What it sees on your screen, and your voice, go to the AI service that you choose. On the phone that is Google.
- **Android:** we tried it on a virtual phone with Android 13, and an earlier build on a Samsung Galaxy A22. The file is signed with a public test key, so take it only from this page.
- **iPhone:** nobody has tried it on a real iPhone yet. It opens in Apple's simulator.
- **Check a file:** `gh attestation verify <file> --repo oussama2210/skymit` shows that GitHub built it from this code.
