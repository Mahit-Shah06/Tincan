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
- The server in `server/` knows usernames, a locked form of each password, profiles, keys, who is online and who
  knocks on whom, and nothing else. It also names Tincan's own relays, from `RELAYS` in `server/wrangler.jsonc`.
  Files, chat and calls go straight between two people, or through a relay when their networks allow no direct path,
  Tincan's own first and a public one of iroh if that is gone, and people always see which: `node::find_direct` waits
  for one, and `node::follow_path` tells when it changes.
- Online is not connected. Only `Hub::connect` makes a connection people see; `Hub::visit` makes a quiet one.
- Whatever arrives from someone else is checked where it is read: lengths in `wire.rs`, names of files in
  `files::safe_parts`, who may say what in `hub.rs`.

## Layout

| Path | What |
| --- | --- |
| `core/src/hub.rs` | The one task that owns all state. Takes a `Command`, gives an `Event` |
| `core/src/hub/post.rs` | Messages, groups, and catching up whoever was away |
| `core/src/hub/moves.rs` | Files that wait, and going on with them after a restart |
| `core/src/talks.rs` | Signed messages, and keeping them on disk |
| `core/src/node.rs` | Finding people, calling them, and the path between them |
| `core/src/desk.rs` | Talking to the username server |
| `core/src/safety.rs` | The number both sides compare |
| `core/src/wire.rs` | What two Tincans say to each other |
| `core/src/files.rs` | Sending and keeping files |
| `core/src/disk.rs` | The one thread that writes |
| `core/src/voice.rs` | A call: microphone, echo, Opus, lost packets, speaker |
| `core/src/hush.rs` | Taking noise out of a voice, on processors quick enough for it |
| `core/src/overhear.rs` | The sound of a window or of the computer, on Windows |
| `core/src/tape.rs` | Voice messages |
| `core/src/screen.rs` | Recording, encoding and watching a screen |
| `core/src/graphics.rs` | Recording and encoding on the graphics card, on Windows |
| `core/src/graphics/watch.rs` | Watching a screen on the graphics card, on Windows |
| `core/src/vaapi.rs` | Encoding on the graphics card, on Linux |
| `core/src/peek.rs` | What a link leads to: its title and picture, from public websites only |
| `core/src/newer.rs` | Whether GitHub has a newer version, getting it, checking its seal and putting it in place |
| `core/src/saved.rs` | Name, key, friends, groups and settings on disk |
| `core/examples/peer.rs` | Someone who agrees to everything, for the screenshots |
| `app/src/app.rs` | The window: events, pages, asking, calls |
| `app/src/shelf.rs`, `talk.rs`, `screen.rs` | Its pages |
| `app/src/swipe.rs` | Swiping a message to reply |
| `app/src/pane.rs` | Parts of the window that are drawn only when they change |
| `app/src/smile.rs` | Choosing an emoji. `app/assets/emoji.txt` has them all, with their names in Unicode |
| `app/src/sticker.rs` | Keeping stickers, and sending and showing them. They travel as files with a name from `core/src/sticker.rs` |
| `app/src/writing.rs`, `input.rs` | Writing, pasting and recording a message, and every field for text |
| `app/src/hunt.rs`, `links.rs` | Searching a chat, and links in messages |
| `app/src/peek.rs` | The card under a message with a link |
| `app/src/glide.rs` | Scrolling a chat smoothly, and the button to its newest message |
| `app/src/mention.rs` | Mentioning someone in a group with `@` |
| `app/src/offline.rs` | The bar that says you are not connected |
| `app/src/side.rs` | Friends and groups beside a chat, and your status |
| `app/src/sheet.rs`, `unfold.rs`, `card.rs` | What opens over them: settings and sound and the menu of their sections, people and groups |
| `app/src/clock.rs`, `photo.rs`, `crop.rs` | Days and times, photos made small, and choosing the part of one to use |
| `app/src/stitch.rs`, `linen.rs` | Drawing patches, letters and cloth as thread, and putting them on the screen |
| `app/src/cord.rs` | The thread to someone in a conversation |
| `app/src/reel.rs`, `gaze.rs` | Pictures that move, and looking at one up close |
| `app/src/pc.rs`, `small.rs`, `over.rs` | What only Windows does: keys inside games, the icon by the clock, who talks over a game, and the chat over it |
| `app/src/keys.rs`, `login.rs`, `perch.rs` | What only Linux does: keys that work from any window, opening the one that runs, starting with the computer, and the icon by the clock |
| `app/src/android.rs`, `android/` | What only the phone does |
| `server/` | The username server: `bun run deploy` puts it on Cloudflare, together with the website |
| `site/index.html`, `landing.ts` | The front page of the website |
| `site/build.ts`, `blocks.ts` | Makes the pages of the guide from `docs/guide/`, and stops at a link that leads nowhere |
| `site/art.ts`, `stitch.ts`, `cord.ts` | The app's thread in a browser. The animals and letters are read from `app/src/stitch.rs` |
| `docs/guide/` | How Tincan works, for everyone. Change it together with what it describes |
| `docs/guide/drawings/` | The drawings of the guide. Each opens in Excalidraw, and is exported as SVG with its scene embedded |
| `packaging/seal.sh` | Signs the list of a release's files. Its output goes into every release as `tincan.seal`, or nobody can update to it |
| `packaging/install.sh` | Installs the newest release on Linux, with what it needs |
| `packaging/`, `assets/` | What goes into the releases, the icon and the pictures of the README |
| `tests/screenshots.sh` | Uses the app with real peers: files, a call that must be heard, screens that must arrive |
