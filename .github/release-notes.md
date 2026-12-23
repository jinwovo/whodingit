**New in 0.2.0:** cards about black windows now say what ran, not just who did it.

- **The command and the hook.** `format.js ran git status` instead of `Ran cmd.exe`. This works for the usual shells, npm, npx, node, python, git and many more. A card never repeats a whole command line, because that could hold a password.
- **The right culprit.** When an app starts `git.exe` or `tasklist.exe` with a window, the card now blames the app. It used to blame Git.
- **Tasks that run a batch file.** The card now finds the name of the scheduled task behind them.
- **For scripts.** `--watch` has two new fields for black windows, `ran` and `via`.

---

Download **whodingit.exe** below and run it. A cat moves in next to the clock. Press <kbd>Win</kbd> + <kbd>Shift</kbd> + <kbd>D</kbd> after the next mystery ding, or right-click the cat and choose **Stage a crime** to see it work right away.

The exe is not signed, so your browser or Windows may warn you the first time. In the Windows warning, choose **More info**, then **Run anyway**. If you have the [GitHub CLI](https://cli.github.com), you can check that the exe was built from this source by GitHub Actions:

```
gh attestation verify whodingit.exe --repo jinwovo/whodingit
```
