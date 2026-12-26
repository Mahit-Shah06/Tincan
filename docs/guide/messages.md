# Messages

A message goes straight to the other device and is kept there and here, nowhere else. If your friend is away, it waits with you. In a group, everybody carries the letters of everybody.

## What a message is

In the code it is called a **letter**, and it has five parts.

```bytes
who | From | The key of the writer
when | At | The writer's clock
what | Body | Text, a reply, files, a reaction, a change
which | Id | A random number
proof | Seal | A signature, in groups
```

Changing, deleting and reacting are letters too. "Delete for everyone" does not reach into another computer. It sends a letter that says "forget that one", and every Tincan that gets it does so. The old letter leaves a small gravestone behind, or a third member who missed the news would bring it back.

## Each letter has a mark

Two Tincans often need to ask "do you have this one?". Sending the letter to find out would be silly. So each has a **mark**: the letter goes through a hash function called BLAKE3, and the first 8 bytes of the result are its name.

The same letter gives the same mark on every device, with nobody handing out numbers. Two different letters with the same mark are possible in theory, but in a chat of a million letters the chance is about one in forty million.

A reply carries the mark of what it answers, not a copy of it. Files have a number of their own that both sides know, so a picture, a voice message or a sticker can be answered just like a text. A Tincan older than 1.5.0 shows the reply, but not which file it is about.

## To a friend who is away

```thread
You, Chidi
You: Chidi is offline. The letter is saved and marked as owed
Chidi: Starts the computer in the evening
You -> Chidi: A quiet visit, without ringing
You -> Chidi: `Letter`, with the time you wrote it
Chidi -> You: `Arrived`, with its mark
You: No longer owed. Hang up after a minute
```

The letter counts as delivered only when `Arrived` comes back. If the line breaks one moment earlier, it is sent once more. Chidi's side sees that it has this mark already and keeps one.

Both of you have to be online at the same time for this. That is the honest price of having no company in the middle.

## In a group

A group has no owner and no home. It is a number, a name and a list of members, and each member has a copy.

Suppose Ben writes while you are asleep, and then goes to sleep too. How do you ever get it? From Chidi, who was there.

![In the evening Ben sends Chidi a letter with a seal and goes to sleep. In the morning you ask Chidi what you missed, and get the same letter with the same seal.](drawings/gossip.excalidraw.svg)

In the words of the two programs:

```thread
You, Chidi, Ben
Ben -> Chidi: A letter to the group, sealed by Ben
Ben: Goes offline
You: Come online
You -> Chidi: `Have`: these are the marks I know
Chidi -> You: Here are the ones you miss, with Ben's letter
You: The seal is Ben's, so it is real
```

This way of spreading news is called **gossip**, and it works just as it does in a village.

It raises a question: how do you know that Chidi did not invent something and say that Ben wrote it? That is what the seal is for. Ben signs the text, the time, the group and the number with a secret key. Anyone can check it with Ben's public key, and nobody else can make one. A letter that changes on the way no longer fits its seal, and is dropped.

Letters between two people carry no seal, because they need none. The line itself already proves who is speaking.

## The name of a group

Any member can rename a group. The new name goes to the others as `Named`, together with the time of the change. If two people rename it, the later one wins on every device, whoever hears of it first. Whoever was away hears it from any other member on coming back.

## Calling somebody by name

An `@` in a group offers the names of its members. What is sent is plain text, `@Ben`, and nothing more. Each Tincan looks for its own name in what arrives, and tells you even if you have made the group quiet.

## What a link leads to

Under a message with a link stands a card with the title and the picture of the page. Nobody sends it along. Your own Tincan asks the website when the message comes into view, in [`peek.rs`](../../core/src/peek.rs), and so does your friend's.

That means the website sees your IP address, as if you had opened the page. If you would rather not have that, switch off **Show what links lead to** in the settings under Network. While you are set to be offline, nothing is asked.

A link could also point into your own home, at your router for example. So Tincan looks up the address first and asks only if it is a public one, again after every redirect. It reads at most 1 MB of a page and runs nothing in it.

## Stickers

A sticker is a small file, a PNG or a GIF of at most 1 MB, with a name like `Sticker 4be19c02d7a35f68.png`. Tincan knows it by that name and shows it without a frame. From a friend or in a group it is fetched at once. From anybody else it waits for your yes, like every other file. It is kept in a folder of its own, not between your downloads.

## On your disk

Each chat is a text file in [`talks`](../../core/src/talks.rs), with one line of JSON for each letter. New ones are added at the end and nothing before them is touched, so a crash cannot damage what is already there. Only when something is deleted is the file written anew, without it.

When Tincan starts, it reads all chats into memory. That sounds like a lot, but a short letter takes about 300 bytes, so ten thousand of them are 3 MB, less than one photo. From then on, opening a chat and searching it need no disk. The window is given a hundred at a time, and more as you scroll up.

## Clocks

There is no common clock. Each letter has its writer's time, and a computer can be an hour off. So a letter that arrives live gets the time of **your** clock. One that comes late keeps the time it was written, or it would stand in the wrong place, but never a time that is still to come.
