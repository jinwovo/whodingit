<p align="center"><img src="assets/detective.svg" width="120" alt="A cat in a detective hat, looking through a magnifying glass"></p>
<h1 align="center">whodingit</h1>
<p align="center"><b>New ding, who dis?</b></p>
<p align="center">Something on your PC just dinged, flashed a black window or stole your focus.<br>Press <kbd>Win</kbd> + <kbd>Shift</kbd> + <kbd>D</kbd> to see which app did it.</p>
<p align="center"><a href="https://github.com/jinwovo/whodingit/releases/latest"><b>Download for Windows</b></a> &nbsp;·&nbsp; 0.6 MB, no installer, no admin rights, no network</p>

<p align="center"><img src="docs/img/demo.webp" width="880" alt="Someone is writing a novel when the PC dings. They press Win+Shift+D and a card slides in: that ding was Contoso Chat, 14th offense. Then a black window flashes by. The same keys name Fabrikam Updater, started by a scheduled task."></p>
<p align="center"><sub>The desktop is a drawing and the apps are made up. The cards come from the real app.</sub></p>

## Four mysteries, one shortcut

<p align="center">
  <img src="docs/img/case-sound.png" width="400" alt="Case card: that ding was Contoso Chat, which sent a notification">
  <img src="docs/img/case-flash.png" width="400" alt="Case card: that black window was Fabrikam Updater, started by a scheduled task">
  <img src="docs/img/case-focus.png" width="400" alt="Case card: your focus was taken by Contoso Meetings while you were in Notepad">
  <img src="docs/img/case-device.png" width="400" alt="Case card: that ding was probably a USB receiver that was just disconnected, 9th offense">
</p>

- **What was that sound?** Names the app, even if Windows played the sound for it.
- **What was that black window?** Names the app that opened it, what ran in it and the scheduled task behind it.
- **Who stole my focus?** Names the app that jumped in front of you while you were typing.
- **What just disconnected?** Names the device behind the USB sound. The 9th offense is probably a loose cable.

## Is it your coding agent?

On Windows, Claude Code, Codex, opencode and the like run `git`, hooks, status lines and MCP servers in the background. Whenever one of these isn't hidden, a black window flashes up, and sometimes it swallows what you are typing. People have been hunting such windows with Process Monitor and scripts of their own ([Claude Code](https://github.com/anthropics/claude-code/issues/14828), [Codex](https://github.com/openai/codex/issues/34266), [opencode](https://github.com/anomalyco/opencode/issues/52266)).

<p align="center"><img src="docs/img/case-agent.png" width="508" alt="Case card: that black window was Contoso Agent, 41st offense. Its hook format.js ran git status. Earlier windows ran npx weather-mcp, npm run lint and tasklist."></p>

The card names the agent, the command and the hook in between. If it's a hook of your own, you can make the window go away: pass `windowsHide: true` to Node's `spawn` or `exec`, or `creationflags=subprocess.CREATE_NO_WINDOW` to Python's `subprocess.run`. If it isn't, you know what to write in the bug report.

## Try it

1. Download [`whodingit.exe`](https://github.com/jinwovo/whodingit/releases/latest/download/whodingit.exe) and run it. A cat moves in next to the clock, possibly behind the `^` arrow.
2. Right-click the cat and choose **Stage a crime**, or wait for a real one.
3. Press <kbd>Win</kbd> + <kbd>Shift</kbd> + <kbd>D</kbd>.

The card never takes your focus, and it leaves after nine seconds. Its buttons take you to the Windows setting that can stop it, show you the program's file, or copy the card as a picture for the team chat.

The exe is not signed, so Windows may warn you the first time. Choose **More info**, then **Run anyway**. Every release is built from this source by [GitHub Actions](.github/workflows/release.yml), with a [public record](https://github.com/jinwovo/whodingit/attestations) that ties the exe to the code. You can also [build it yourself](#build-it-yourself).

## Does it catch the right one?

115 incidents were staged on one Windows 11 PC, and every answer was checked against the real culprit.

| Incident | Named correctly |
|---|---|
| App plays a short sound | 25 of 25 |
| Notifications from two apps in a burst | 5 of 5 |
| Black window in Windows Terminal | 25 of 25 |
| Black window in the classic console, half of them on screen for about 13 ms | 30 of 30 |
| What ran in a black window, such as `tasklist` or a hook | 20 of 20 |
| App takes the focus | 10 of 10 |

Nobody was falsely accused. You can hold the same lineup on your own PC. It takes a minute and flashes a lot of windows:

```
cargo test --release --test lineup -- --ignored --nocapture
```

Real life is messier than a lineup, so every card carries a stamp that says how sure it is. **Caught red-pawed** means there is direct evidence, such as the process that owns the sound or the window. **Prime suspect** means Windows kept quiet and this is the best guess.

## How it works

Windows knows the answers. It just never tells you.

**Sounds.** The volume mixer would give the culprit away, if you could open it within half a second. Windows keeps a level meter for every speaker and one for every app. whodingit watches the speaker's meter and reads the app meters as soon as it moves. Screen recorders and remote desktops hear every sound too and look just as guilty, so the app that opened its audio stream a moment ago gets the blame.

**Notifications.** Windows plays these sounds itself, so the meter only says "Windows". whodingit looks up which app had a notification waiting. That takes some care: Windows shows one at a time, about seven seconds apart, so in a burst the third sound comes long after the third notification. whodingit replays the queue to work out whose turn it was.

**Black windows.** Windows opens one for every console program, unless the app that starts it says not to. So the program in the window is innocent: `git` and `cmd.exe` only do as they are told. The quickest windows are gone again after 13 milliseconds, so whodingit writes down the owner the moment a console is created. Then it walks up the family tree, past shells, scripts and tools, to the app that sent them. On the way it looks at what each of them was told to do. That is how the card can say `format.js ran git status`. If the trail ends at a script, the script gets the blame.

**Focus.** Apps come to the front all day long, mostly because you asked them to. A case is opened only if you didn't: no click and no <kbd>Alt</kbd>, <kbd>Ctrl</kbd>, <kbd>Win</kbd> or <kbd>Enter</kbd> just before, and no app you opened a few seconds ago that was still loading.

## What it never does

- **Go online.** The exe does not link a single networking library. `dumpbin /dependents whodingit.exe` shows you.
- **Log your keys.** There is no keyboard hook. To tell your own window switches from a theft, it checks whether a mouse button, <kbd>Alt</kbd>, <kbd>Ctrl</kbd>, <kbd>Win</kbd>, <kbd>Enter</kbd>, <kbd>Esc</kbd> or <kbd>Print Screen</kbd> is down. Letters, digits and symbols are none of its business.
- **Read your stuff.** Window titles, notification texts and the sound itself stay unread.
- **Repeat a command line.** They can hold passwords and paths, and cards get shared. You only see the name of a program, script or package, the folder of an `index.js`, and the subcommand of well-known tools, such as the `status` in `git status`.
- **Write files.** Cases live in memory and are gone when you quit. **Start with Windows** adds one registry entry, and it is off until you turn it on.
- **Slow you down.** Idle, it uses 0.2% of one processor core. Memory starts at 2 MB and stayed below 20 MB after 400 cards.

## Limits

- The plain Windows alert beep is anonymous. You get a prime suspect: the app that opened a dialog at that moment, or else the one in front.
- A sound from a website counts as the browser's. It can't tell which tab.
- Some agents hand commands to their shell through a pipe or a variable. Then the card can only say `bash.exe`.
- The app behind a notification can be named only while **Settings > Privacy & security > Notifications** lets apps access your notifications.
- The USB sound is matched by timing. So far that has been tested with a virtual drive, not with a real cable. If it names the wrong device, please [open an issue](https://github.com/jinwovo/whodingit/issues/new/choose).
- Windows 10, ARM and touch screens should work, but nobody has tried them yet.
- What woke your PC at 3 a.m. is still an open case.

## Use it in a script

`--watch` prints one line of JSON per case and shows nothing on screen. A case is printed again, with the same number, when more is known about it.

```powershell
.\whodingit.exe --watch |
  ForEach-Object { $_ | ConvertFrom-Json } |
  Where-Object kind -eq 'flash' |
  Select-Object app, ran, via, started_by
```

`kind` is `sound`, `flash` or `focus`, and `verdict` is `caught` or `suspect`. For a black window, `ran` is what ran in it, such as `git status`, and `via` is the script in between, such as `format.js`.

## Build it yourself

You need [Rust](https://rustup.rs) with the Visual Studio C++ build tools.

```
cargo build --release
```

The result is `target\release\whodingit.exe`. [CONTRIBUTING.md](CONTRIBUTING.md) shows you around the code.

## Others on the case

[WhoDat](https://github.com/john-cornell/WhoDat) names the app behind the last sound, and [FocusLogger](https://github.com/JocysCom/FocusLogger) keeps a log of every focus change. Both were here first.

## License

[MIT](LICENSE). Case closed? A star helps the next victim find the detective.
