# What goes over the line

Two Tincans speak a small language with 25 kinds of message. Each is a few bytes long. Everything that arrives is measured before it is believed.

## Three kinds of traffic

One connection carries three things that need different care.

![One sealed connection with three lanes: a long stream with messages in order, one stream each for a film and a screen, and numbered voice packets of which the seventh is lost.](drawings/cable.excalidraw.svg)

| Kind | Used for | If a packet is lost |
| --- | --- | --- |
| One long stream | Messages, and arranging everything else | It is sent again, and order is kept |
| A stream for each job | One file transfer, or one screen | It is sent again, and other streams go on |
| Datagrams | Voice | It is gone, and the [listener covers the hole](voice.md#when-packets-are-lost) |

Sound comes before pictures, and pictures come before files.

## One message

Every message on the long stream looks like this.

```bytes
4 bytes | Length | How much follows, at most 256 KiB
1 byte | Kind | Hello, Letter, Offer, Call and so on
the rest | Contents | The fields one after the other, without their names
```

The format is **postcard**. Compare it with JSON, which most of the web speaks. JSON writes `{"room":42,"on":true}`, 21 letters that repeat the names of the fields every time. Postcard writes `42` and `1`, because both sides know the order already. It also writes small numbers in fewer bytes than large ones.

That has a price. If one side adds a field, the other reads nonsense. So the two agree on a version while the line is being tied. Tincan offers `tincan/5` and still understands `tincan/4` and `tincan/3`. If they have none in common, there is no connection, instead of a confused one.

## Saying hello

```thread
You, Chidi
You -> Chidi: `Hello`, my name, my address, am I only visiting
Chidi -> You: `Hello`, the same from me
Chidi: Is this a friend? If not, ask Chidi
Chidi -> You: `Accept`
You -> Chidi: `Profile`, `Mood`, and letters that waited
```

Until `Accept`, nothing else counts. A stranger can say hello and wait, and that is all.

## The whole language

| About | Messages |
| --- | --- |
| Meeting | `Hello`, `Accept`, `Decline`, `Stay`, `Befriend`, `Profile`, `Mood` |
| Writing | `Letter`, `Arrived`, `Have`, `Want`, `Typing` |
| Groups | `Invite`, `Named`, `Left` |
| Files | `Offer`, `Answer`, `Stop`, `Pause`, `Resume`, `Kept` |
| Calls | `Call`, `Muted`, `Watch`, `Seen` |

They are one `enum` in [`wire.rs`](../../core/src/wire.rs), so a message is always exactly one of these and never half of another. One that makes no sense at the moment, like an `Accept` nobody waited for, is ignored.

## Believe nothing

The other side may be broken, old or mean. So everything is checked at the one place where it is read, and nowhere else has to wonder.

- A length is compared with its limit before any memory is set aside for it. Otherwise "here come four billion bytes" would be an attack four bytes long.
- Names have at most 40 characters, and messages 32 KiB.
- Characters that do nothing but turn text around are removed. With them, `exe.photo` can be made to look like `photo.exe`, and the reverse.
- Who may say what is decided in the [hub](architecture.md#one-task-owns-everything). A `Letter` for a group you share with somebody else is dropped, however well it is written.
