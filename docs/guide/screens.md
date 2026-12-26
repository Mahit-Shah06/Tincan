# Screens

A screen is recorded, turned into H.264 video and sent, up to 60 times a second. The hard part is not the picture. It is to notice within half a second that a line has become slower, and to send less before anybody sees it stall.

## From screen to screen

```flow
Record: Windows hands over pictures that stay on the graphics card. Elsewhere they are copied to memory.
Shrink: To the size that fits the line right now.
Encode: The picture becomes H.264, on the graphics card if there is one that can.
Send: On its own stream, before files and after voice.
Decode: On the graphics card again, or by the processor.
Confirm: The watcher answers "seen" for every picture.
```

## Why it needs squeezing

A picture of 1920 by 1080 dots is 8 MB. Sixty of those are almost 500 MB a second, four times what a gigabit cable carries. H.264 makes about 1 MB a second of it, and uses one simple fact: a picture is mostly the same as the one before.

So the first is sent whole, and is called a **key frame**. Those after it only say what moved and what is new. If you type a letter, very little is sent. If nothing changes, Tincan stops sending after a moment.

![The first frame is a whole picture and large. The two after it only hold what moved, and are small.](drawings/frames.excalidraw.svg)

There is a catch: whoever comes in later has nothing to add the changes to. A new watcher therefore waits for a whole picture, and Tincan makes one at once.

## Reading the line

How does the sender know that the line is getting full? It cannot see that directly. It sees which pictures were confirmed, and how late.

```thread
You, Chidi
You -> Chidi: Pictures 101, 102, 103
Chidi -> You: Seen, seen, seen
You: Quick answers. There is room
You -> Chidi: Pictures 104 to 110
Chidi -> You: Seen, much later
You: Something is queueing. Make them smaller
```

When the oldest unconfirmed picture is 280 ms later than the line normally needs, the line counts as clogged.

## A ladder of nine steps

Tincan does not turn a smooth knob. It climbs a ladder, and each step is a size, a rate and a number of pictures a second.

| Step | Sharp | Smooth |
| --- | --- | --- |
| Best | 2560 wide, 20 Mbit/s, 60 a second | 1920 wide, 20 Mbit/s, 60 a second |
| Start | 1280 wide, 2 Mbit/s, 30 a second | 960 wide, 2 Mbit/s, 60 a second |
| Worst | 640 wide, 150 kbit/s, 15 a second | 400 wide, 150 kbit/s, 15 a second |

**Sharp** gives up movement first, so that text stays readable. **Smooth** gives up size first, so that games and films stay fluid.

Going down is quick: up to two steps, half a second after trouble. Going up is slow: one step after four calm seconds. If a step up failed, the next try waits twice as long, up to two minutes. Without that, the picture would jump up and down forever on a line that is almost good enough.

## One slow friend

Suppose four people watch, and one is on a train. If everybody got what the train can take, one bad line would ruin it for all. Encoding for each of the four would be too much work.

Tincan makes two. The good picture goes to all who can take it. A second, smaller one is made only if somebody needs it, and only for them.

![Your screen is encoded once as a good picture for Ben, Chidi and Ada, and a second time, smaller, only for Zoe on a train.](drawings/two.excalidraw.svg)

## Two ways to do the work

H.264 is so common that graphics cards have a separate part for it, which hardly uses power. On Windows, Tincan keeps the picture on the card from recording to encoding, in [`graphics.rs`](../../core/src/graphics.rs), and never copies it to memory. A game beside it barely notices.

On Linux, Tincan reaches that part of the card through **VA-API**, in [`vaapi.rs`](../../core/src/vaapi.rs), if a driver for it is installed. The picture is copied to memory once and from there to the card, which then shrinks and encodes it. Before the first real picture, the card has to draw a small one, half red and half blue. Tincan decodes it and looks at the colours. A card that gets them wrong is not used.

Cards and drivers are all a little different, though, and some fail in the middle. So there is always a second way: **OpenH264**, which runs on any processor. If the card gives up, Tincan changes over while the stream goes on. The watcher keeps the first pictures for the same reason. If the card shows nothing, they are played again through the other way.

## The sound of a film

On Windows, Tincan can also send what a window plays. It asks the system for the sound of that one program, or of everything except Tincan. Otherwise your friends would hear themselves. That sound goes the same way as [voice](voice.md), in stereo.
