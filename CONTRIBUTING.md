# Joining the force

The most useful thing you can send is a mystery that whodingit got wrong. [Open an issue](https://github.com/jinwovo/whodingit/issues/new/choose) with what the card said and what it really was.

## Around the station

| File | Job |
|---|---|
| `src/ears.rs` | Hears sounds and works out which app made them |
| `src/toast.rs` | Works out whose notification it was |
| `src/plugs.rs` | Notices devices that come and go |
| `src/eyes.rs` | Watches for black windows and stolen focus |
| `src/suspects.rs` | Turns a process id into a name, a file and a parent |
| `src/errand.rs` | Turns a command line into a word or two, such as `git status` |
| `src/tasks.rs` | Finds the scheduled task behind a program |
| `src/case.rs` | The list of cases, and all the wording |
| `src/card.rs` | Draws the card |
| `src/app.rs` | Tray icon, shortcut and the card's window |
| `src/perp.rs` | Harmless crimes for **Stage a crime** and the tests |

The decisions (who started a sound, whose turn it was in a burst of notifications, who is behind a black window, whether you opened a window yourself) are plain functions with unit tests. If you change one, start with a test that fails.

## Checks

```
cargo fmt --check
cargo clippy --all-targets --features docs -- -D warnings
cargo test
```

If you touch the detectors, hold a lineup as well. It stages 115 incidents on your desktop, takes about a minute and has to end with 0 wrong. Leave the mouse and keyboard alone while it runs. If your PC commits a real crime in that minute, it is listed as wrong too, so look at the name before you worry.

```
cargo test --release --test lineup -- --ignored --nocapture
```

## House rules

- No network code, no keyboard hook, no admin rights, no files written.
- A wrong name is worse than no name. If the evidence is thin, the stamp says **Prime suspect**.
- Cards get shared. Nothing from a command line gets on a card, except names that `src/errand.rs` lets through.
- The card never takes the focus.

## Pictures

Every picture in the README can be made again. The cards are drawn by the app itself, with made-up apps from `docs/samples`. You need Node 22, Edge, and Python with Pillow.

```
cargo run --release --features docs -- --render docs/samples target/pictures
node docs/demo/make.mjs
python docs/demo/animate.py
```
