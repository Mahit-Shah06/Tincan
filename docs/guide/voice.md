# Voice

Your voice is cut into slices of 20 milliseconds, cleaned, squeezed to a tenth of its size or less, and sent off without waiting for an answer. The other side keeps a small store, fills the holes and plays.

## The way of one slice

```flow
Microphone: 48,000 measurements a second, in blocks of 10 ms.
Cleaning: Takes out the echo of your loudspeaker and the noise around you, and evens out how loud you are.
Squeezing: Opus turns 1,920 bytes into about 160.
Sending: One datagram. It is never sent again.
The store: Slices wait about 60 ms, so that a late one is still in time.
Unpacking: Opus makes sound again, and guesses what is missing.
Mixing: Everyone in the call is added together, each as loud as you set them.
Loudspeaker: The same 48,000 a second.
```

## Why it is not sent again

If a piece of a file is lost, it is sent again, because a file with a hole is useless. With voice it is the other way round. A word that comes half a second late is worse than one that is a little rough.

So voice travels in datagrams, which are allowed to get lost. Each has a small label.

```bytes
1 byte | Kind | Voice, the sound of a film, or two slices at once
4 bytes | Number | Shows what is missing, and what came in the wrong order
about 160 bytes | Opus | 20 ms of sound
```

## How Opus works

Opus is the format most calls on the internet use. A plain recording stores every measurement. Opus stores a description.

A voice is a buzz from your throat, shaped by your mouth. For speech, Opus sends how high the buzz is and how the mouth is shaped, and the other side makes a voice from that. For music it splits the sound into pitches, and spends few bytes on those that a louder neighbor hides from your ear. It can change between the two from one slice to the next.

## When packets are lost

![Packets 6, 7 and 8 each hold one slice and a rough copy of the one before. Packet 7 is lost. What you hear is slice 6, the rough copy of 7 out of packet 8, and slice 8.](drawings/copy.excalidraw.svg)

Three things are tried, in this order.

1. **Look into the next one.** Each packet also has a rough copy of the slice before it. If number 7 is missing and 8 is there, the copy in 8 fills the hole. This is called **forward error correction**.
2. **Guess.** If 8 is missing too, Opus goes on with the last sound and fades it. For a fiftieth of a second your ear rarely notices.
3. **Start over.** After more than five in a row there is nothing left to guess from.

On a weak line, each packet has two whole slices, so that fewer packets have to make it.

You can try the first two on the [front page](/#voice).

## The store

Packets leave evenly and arrive in bunches. If each was played at once, you would hear stuttering. So the listener lets a few gather before beginning. That is a **jitter buffer**.

![Eight slices are sent evenly, arrive in bunches, wait in the store for a moment and are played evenly again.](drawings/store.excalidraw.svg)

A large store is safe and slow, a small one quick and brittle. Tincan starts with 60 ms, adds 40 when it ran dry, and takes back 20 after ten calm seconds. When it has to shorten the store, it blends two slices into each other, so you hear no click.

## Echo

Your loudspeaker plays Chidi. Your microphone hears that, and Chidi would hear themself, a moment late. The **echo canceller** knows what is being played. It learns how your room changes that sound on its way to the microphone, and subtracts it. What is left is you. The library for this is [sonora](crates.md#sound).

## Noise

A fan always sounds the same, so it can be measured and subtracted. A keyboard, a dog or a street cannot. For those, Tincan uses **DeepFilterNet3**, a small neural network that has heard many voices and many noises, and keeps what sounds like a voice. It runs on your own computer, and nothing you say goes anywhere for it. It listens 30 milliseconds ahead, so your voice leaves that much later.

Loudness is evened out after that. The other way round, the pauses between your words would be made louder, with all the noise in them.

The network needs a processor with AVX2, which most computers since 2015 have. On a phone and on older computers, sonora takes out the steady noise instead. Music is not a voice either, so switch off **Quieten noise** in the settings when you want to play some.

## As good as the line allows

| Line | Voice | Film sound |
| --- | --- | --- |
| Straight and clear | 64 kbit/s | 160 kbit/s |
| Through a public relay | 32 kbit/s | 64 kbit/s |
| Weak | 24 kbit/s | 48 kbit/s |

In a group, each listener gets the grade that fits their line. You speak once, and it is squeezed three times. That is cheap, and one person with bad Wi-Fi does not make it worse for everybody.

When you say nothing, nearly nothing is sent.

## No meeting room

A call with five people has no center. Each sends to four and hears four. A company would mix it all on its own computer, and would have to hear you to do that. The price is that your upload grows with each person: four listeners at 64 kbit/s make about 256.
