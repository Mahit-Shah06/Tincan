# Building and testing it

GitHub builds Tincan for four systems, and tests it by using it: two of them connect, call each other and share a screen, and a machine listens whether the voice comes through.

## If you want to change something

Fork it, push a branch, and open a pull request. [`ci.yml`](../../.github/workflows/ci.yml) does the rest, and you can download what it built from the page of its run.

To build it yourself you need Rust and the usual libraries. On Ubuntu they are listed at the top of that file, under `LINUX_PACKAGES`. Then:

```
git clone --recursive https://github.com/SpreadSheets600/Tincan
cd Tincan
cargo run --release -p tincan
```

The first time takes a while, because all 900 crates are built. If you set `TINCAN_HOME` to an empty folder, you get a second Tincan with its own key, beside the one you use.

## What is checked

```flow
Form: `cargo fmt` and `clippy`. A warning counts as an error.
The server: Its types, and then real questions to a real one that runs on the test machine.
The core: Small parts first, such as names, seals and lost packets. Then two complete Tincans talk to each other.
The app: Built for Linux and Android each time, and for Windows and macOS when it matters.
The whole thing: The app is opened, and used. Only when someone asks for it.
```

The last one takes the longest, and runs when `look` is ticked for the CI workflow on GitHub. [`screenshots.sh`](../../tests/screenshots.sh) opens the real app with real peers. A machine voice speaks into a pretend microphone. At the other end, the loudspeaker is recorded and has to be loud enough. A screen is shared, and at least 30 pictures of it have to arrive within a few seconds. At the end there are screenshots of everything, for a person to look at.

![A machine speaks into a pretend microphone. One Tincan calls another. Its pretend loudspeaker is recorded, and the recording has to be loud enough.](drawings/ear.excalidraw.svg)

## Finding your way

[`AGENTS.md`](../../AGENTS.md) says which file does what. Good places to begin:

- [`wire.rs`](../../core/src/wire.rs) is short, and shows all that two Tincans can say.
- [`hub.rs`](../../core/src/hub.rs) is long, and shows what happens then. Begin at `async fn run`.
- [`safety.rs`](../../core/src/safety.rs) is the shortest one that does something interesting.

There are no comments in the code. Names have to say what a thing does, and each commit says why.

## This guide and this site

The chapters are Markdown in [`docs/guide`](../../docs/guide), so they can be read on GitHub as well. A small script in [`site`](../../site) turns them into pages, and stops if a link leads nowhere.

The drawings in [`drawings`](drawings) are made with [Excalidraw](https://excalidraw.com). Each is a picture that also holds its own drawing. Open one there, change it, and export it as SVG with **Embed scene** on, over the old one. Keep to the colors it has, because the page swaps those for others in the dark.

```
cd server
bun install
bun run dev
```

That starts the username server and the website together on your own computer, at `http://127.0.0.1:8787`.
