# The window

There is no web page in this app and no picture files of thread. The window is drawn by the graphics card, and every stitch in it is worked out from a few numbers.

## Drawing like a game

Many apps are a web browser in disguise. That is comfortable to build, and takes a few hundred megabytes of memory.

Tincan uses **GPUI**, the library made for the editor Zed. It works the way games do. The program says what should be there, GPUI works out where, and the graphics card fills in the dots. It has shapes for corners, shadows, letters and pictures, and hardly anything else.

## Only what changed

A window that is drawn afresh 60 times a second keeps a laptop warm. So it is divided into four **panes**: the list of friends, the messages, the screens that others show, and your own. [`pane.rs`](../../app/src/pane.rs) keeps the last drawing of each. While the thread at the top swings, the messages below are not even looked at.

A chat of ten thousand messages costs no more than one of ten, because only the ones you can see are laid out.

A notch of a mouse wheel is a jump. [`glide.rs`](../../app/src/glide.rs) gives it to a spring instead, which takes the messages there within a fraction of a second. The arrow that appears when you scroll up takes you back to the newest message in the same way. If you told your system that you want less movement, both jump.

## A patch from a key

Your key is 32 random bytes, and nobody can remember that. So the first bytes choose a patch.

```bytes
byte 1 | Felt | One of eight cloths
byte 2 | Shape | Round, square, scalloped or six-sided
byte 3 | Animal | One of twelve
byte 4 | Threads | One of eight sets of colors
```

That makes 3,072 patches. The same key gives the same one on every device, without anybody sending a picture. It helps you to recognize people. It does not prove who they are, because somebody could try keys until one looks like yours. For proof there is the [safety number](trust.md#the-pattern-and-the-digits).

## How a stitch is made

[`stitch.rs`](../../app/src/stitch.rs) draws thread, dot by dot. For each dot near a stitch it asks:

1. How far am I from the middle of the thread? That says whether I am on it, and how round it looks here.
2. How far along am I? Yarn is twisted, so a fine wave runs across it.
3. Where is the light? It comes from the top left. One side is brighter, and the other lies in shadow.

An animal is a grid of letters in the source, in which each letter is a color. Two such stitches crossed make one square of it. The letters in the headings are made the same way, on a grid of 5 by 7.

The headings and patches on this website use the same rules. When the site is built, it reads the animals out of the app's own source.

## A thread that swings

The thread between you and a friend is not a film. [`cord.rs`](../../app/src/cord.rs) works out how a real one would move.

A string swings in simple shapes: one arch, two halves, three thirds. Those are its **modes**, the same ones that make the notes of a guitar. Tincan adds up the first five. Each is a little spring with its own speed, and the higher ones calm down sooner. If you pull the thread, each spring gets a push according to where you held it.

![A string that swings as one arch, as two halves and as three thirds. Added together they make the shape of the thread.](drawings/modes.excalidraw.svg)

It also tells you things. A message is a pulse that runs along it. A file is a button on its way, at the place that matches the progress. During a call the thread hums with the voices. If the line breaks, it hangs down in two pieces. And if you told your system that you want less movement, it keeps still.

## The same on a phone

On Android the code is the same, with a different layer below it. A narrow window shows one page at a time. What only a phone does, such as staying connected with the screen off, is in [`android.rs`](../../app/src/android.rs) and a little Kotlin beside it.
