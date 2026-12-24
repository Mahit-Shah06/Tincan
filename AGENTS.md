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
- Nothing goes through a third party unless the person switched introductions on. Even then, files, chat and calls
  only go over a direct connection: `node::direct` waits for one, and `node::stay_direct` hangs up without it.
- Whatever arrives from someone else is checked where it is read: lengths in `wire.rs`, names of files in
  `files::safe_parts`, who may say what in `hub.rs`.

## Layout

| Path | What |
| --- | --- |
| `core/src/hub.rs` | The one task that owns all state. Takes a `Command`, gives an `Event` |
| `core/src/node.rs` | Finding people, calling them, and staying direct |
| `core/src/wire.rs` | What two Tincans say to each other |
| `core/src/files.rs` | Sending and keeping files |
| `core/src/saved.rs` | Name, key, friends, groups and settings on disk |
| `app/` | The window |
