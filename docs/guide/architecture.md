# The parts of Tincan

Tincan is a window, a hub and a handful of workers. The window shows things. The hub decides things. The workers do one slow job each: talk to a network, a disk, a microphone or a screen.

## Two halves

The code is split into two crates, and the line between them is strict.

- [`core`](../../core) knows about keys, networks, sound and disks. It has never heard of a button.
- [`app`](../../app) knows about buttons, colors and thread. It has never heard of a socket.

They speak through two lists. The window sends a **command**, such as "say this to Chidi". The hub sends an **event**, such as "this was said". That is the whole border, and it is why the tests can run a complete Tincan without any window.

![The window sends commands to the hub, and the hub sends events back. Between them runs the border of the two crates, app and core. Below the hub are five workers: network, server, disk, sound and screens.](drawings/parts.excalidraw.svg)

Here is one message on its way through them.

```thread
Window, Hub, Network
Window -> Hub: `Command::Say(Chidi, "Hello")`
Hub: Signs it, numbers it, writes it to disk
Hub -> Network: `Message::Letter`
Hub -> Window: `Event::Said`
Network -> Hub: `Message::Arrived`
Hub -> Window: `Event::Arrived`, and the tick appears
```

## One task owns everything

A program that does many things at once has a classic problem. Two of them change the same thing in the same moment, and the result is nonsense. The usual cure is a lock on every shared thing, and then one day two threads wait for each other forever.

Tincan does it differently. Everything it knows, who is online, who is in a call, which file is at which byte, belongs to a single task in [`hub.rs`](../../core/src/hub.rs). Nobody else can touch it. If a worker has news, it puts a note in the hub's letterbox, and the hub reads its letters one at a time.

This pattern is called an **actor**. It has one rule: the hub must never wait. If it needs something slow, it starts a worker and goes on reading. The worker sends a note when it is done.

```flow
A command arrives: You pressed something in the window.
Something was heard: A friend's message came in, or a connection opened or closed.
A worker has news: A file finished, a microphone was unplugged, a picture was drawn.
A clock ticks: Every 40 ms for the sound levels, every 100 ms for progress, every 2 s for calls that dropped, every 6 h for a newer version.
```

`tokio::select!` waits for all of these together and takes whichever comes first.

## Who does the slow work

| Worker | What it does | Where |
| --- | --- | --- |
| Network tasks | One for each connection, and one for each stream on it | [`node.rs`](../../core/src/node.rs), [`wire.rs`](../../core/src/wire.rs) |
| Server task | Keeps one line open to the username server | [`desk.rs`](../../core/src/desk.rs) |
| Disk thread | The only thread that writes what Tincan remembers | [`disk.rs`](../../core/src/disk.rs) |
| Sound threads | Record and play in blocks of 10 ms, and may never be late | [`voice.rs`](../../core/src/voice.rs) |
| Screen threads | Record, encode and decode pictures | [`screen.rs`](../../core/src/screen.rs) |

Tasks and threads are not the same. A **thread** belongs to the system and is expensive. A **task** belongs to a library called Tokio, which runs thousands of them on a few threads. Waiting for a network is cheap, so it is a task. Squeezing a picture keeps a processor busy, so it gets a thread.

## When you start it

```flow
Read the disk: Your key, your friends, your groups and your settings.
Tell the window: It can draw right away, before any network has answered.
Pick up the files: Transfers that were interrupted go back to waiting, at the byte where they stopped.
Open the line: The network endpoint starts, looks around the local network, and picks a relay: Tincan's own, or else the nearest public one.
Knock at the server: If you have a username, it says who else is online.
Settle debts: Letters that waited are handed over to everyone who can be reached.
```

## What it remembers

Everything lies in one folder in your user profile, and you can read most of it with a text editor.

| File | What is in it |
| --- | --- |
| `key` | 32 random bytes. This is you |
| `tincan.json` | Your name, friends, groups and settings |
| `talks/*.jsonl` | One file for each chat, one line for each message |
| `faces/` | Names, status lines and photos of people |
| `moves/` | Files that wait or were interrupted |

A crash or an empty battery must not damage these. Small files are written to a new file first, which then takes the old one's name in a single step. So there is always either the old version or the new one, and never half of each. Chats are only ever added to at the end.

The hub never writes by itself. It hands the work to a thread called `tincan-disk`, which does things in order and in batches. A slow disk then slows down nothing you can see.
