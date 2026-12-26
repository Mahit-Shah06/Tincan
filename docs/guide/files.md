# Files

A file is read from your disk, sent in pieces of one megabyte, and written straight to theirs. Nothing is stored on the way. When the line breaks, the other side says how much it has, and you go on from there.

## A file from start to end

```thread
You, Chidi
You -> Chidi: `Offer`: 3 files, 2.7 MB, these names
Chidi: Presses Save, or is your friend and saves by default
Chidi -> You: `Answer`: yes
You -> Chidi: A new stream with the name, the size and the bytes
Chidi: Writes to `film.mkv.part`
Chidi: All there. Renames it to `film.mkv`
Chidi -> You: `Kept`
```

The name changes only at the end. So whatever is called `film.mkv` in your folder is whole, and never a file that stopped at 80 %.

## The stream

```bytes
1 byte | Files | Says what this stream is for
8 bytes | Id | Which offer it belongs to
8 bytes | From | The byte to begin at
framed | Name and size | Before each file
the rest | Bytes | Just the file, as it is
```

There is no compression. Films, music and pictures are compressed already, and squeezing them again costs time and saves nothing.

## Fast enough

The trick is to never let one part wait for another. One task reads four pieces ahead from the disk while another sends. On the other side one receives while another writes. If either end is slow, the pieces in between fill up, and the sender pauses by itself. That is called **backpressure**, and it is why sending 200 GB takes no more memory than sending 2 GB.

![Your computer reads four pieces of one megabyte ahead from its disk and sends them over the line. On Chidi's computer up to four wait to be written to the disk. Whoever is full makes the one before it wait.](drawings/pieces.excalidraw.svg)

On one laptop, from disk to disk, that made between 245 and 454 MB a second. A wired gigabit network carries 125. So on nearly every network, Tincan is not what you are waiting for.

Through Tincan's own relay a file goes as fast as that computer allows. A public relay is another matter. It is shared by everybody and passes about 50 KB a second. That is fine for messages and for voice, but a film would take all night. The window says when you are on one.

## Going on after a break

Each side could keep its own count of what was sent, and they would disagree, because the last megabytes were on their way when the line broke. So only one count matters: what the **receiver** has on disk.

```thread
You, Chidi
You -> Chidi: Bytes up to about 1.4 GB
Chidi: The line breaks. 1.39 GB are written
You: Tries again until it holds
Chidi -> You: `Resume` from 1.39 GB
You -> Chidi: The rest
```

It works after closing Tincan too. What is on its way is written down in [`moves`](../../core/src/hub/moves.rs) with the place it reached, at least every ten seconds. If you changed the file in the meantime, its size or its time no longer fits, and Tincan stops. Half of one version and half of another would be worse than nothing.

## During a call

A file wants all the room it can get, and voice needs only a little, but at once. On a good line there is space for both. On a weak one during a call, the file drops to a trickle of 16 KB every half second, until the line gets better or you hang up.

## A name from a stranger

A file name comes from another computer, so it is not to be trusted. What if it is called `../../.bashrc`? [`files.rs`](../../core/src/files.rs) looks at each one first.

- A name that climbs out of the folder with `..` is refused, and the file with it.
- Names that Windows keeps for itself, such as `CON` or `NUL`, get a `_` in front.
- Invisible characters that turn text around, so that `gpj.exe` looks like `exe.jpg`, become a `_`.
- If the name is taken, the new file becomes `film (1).mkv`. Nothing is ever written over.
- Never more files or bytes are accepted than were offered.

On Windows the file is marked as coming from the internet, so that the system asks before running it. And Tincan does not open programs or scripts at all. It only shows them in their folder.

## In a group

A file in a group is offered once, with its BLAKE3 hash in the signed letter. A member who missed it can get it from the author, or from anybody who has it. The hash decides whether it is the same file, so it does not matter who hands it over. Unlike a file between two people, one in a group starts over if Tincan is closed meanwhile.
