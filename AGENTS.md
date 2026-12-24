# Tincan

Files, chat, calls and screens, straight from one computer to another. Rust and GPUI.

## Rules

- Builds run on GitHub, not on the owner's machine: push a branch and read `.github/workflows/ci.yml`'s run. Only
  `cargo fmt` runs locally.
- No comments and no docstrings: names and structure say what code does, and commits why.
- Never name or credit an assistant or any other tool a change was made with, in code, commits, branches, pull
  requests, issues, releases or docs.
- Conventional Commits. After the first version: an issue, a branch, and a pull request that closes it, merged with a
  title like `feat: calls (#4)`.
- The server in `server/` knows usernames, a locked form of each password, keys and who knocks on whom, and nothing else. Files, chat and calls only go
  over a direct connection: `node::direct` waits for one, and `node::stay_direct` hangs up without it.
- Whatever arrives from someone else is checked where it is read: lengths in `wire.rs`, names of files in
  `files::safe_parts`, who may say what in `hub.rs`.

## Layout

| Path | What |
| --- | --- |
| `core/src/hub.rs` | The one task that owns all state. Takes a `Command`, gives an `Event` |
| `core/src/node.rs` | Finding people, calling them, and staying direct |
| `core/src/desk.rs` | Talking to the username server |
| `core/src/safety.rs` | The number both sides compare |
| `core/src/wire.rs` | What two Tincans say to each other |
| `core/src/files.rs` | Sending and keeping files |
| `core/src/voice.rs` | A call: microphone, echo, Opus, lost packets, speaker |
| `core/src/screen.rs` | Recording, encoding and watching a screen |
| `core/src/saved.rs` | Name, key, friends, groups and settings on disk |
| `core/examples/peer.rs` | Someone who agrees to everything, for the screenshots |
| `app/src/app.rs` | The window: events, pages, asking, calls |
| `app/src/shelf.rs`, `talk.rs`, `screen.rs`, `sheet.rs` | Its pages |
| `app/src/stitch.rs`, `linen.rs` | Drawing patches, letters and cloth as thread, and putting them on the screen |
| `app/src/cord.rs` | The thread to someone in a conversation |
| `app/src/android.rs`, `android/` | What only the phone does |
| `server/` | The username server: `bun run deploy` puts it on Cloudflare |
| `tests/screenshots.sh` | Uses the app with real peers: files, a call that must be heard, screens that must arrive |
