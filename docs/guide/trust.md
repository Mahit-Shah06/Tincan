# Who you can trust

You can trust the line because it is tied to a key, not to a name. This chapter is about the ideas. What exactly is protected, and where it stops, is in the [security review](../security.md).

## A lock with two halves

When Tincan starts for the first time, it makes a pair of numbers.

- The **secret key** stays on your device. It can sign things.
- The **public key** is for everybody. It can check a signature, but not make one.

The two belong together, and there is no known way to get from the public one back to the secret one. All computers in the world would not manage it by guessing. The method is called **Ed25519**, and your browser uses it as well.

In Tincan, the public key **is** the address. You do not call "the computer at this place on the internet". You call "whoever can sign for this key". A wrong computer cannot answer, just as a wrong key does not turn.

## Tying a line

```thread
You, Chidi
You -> Chidi: A random number made for this call
Chidi -> You: Another one, signed with Chidi's key
You: The signature fits the key I called
You -> Chidi: My signature
Chidi: Now I know who is calling
You -> Chidi: From here on, everything is sealed
```

Both throw their random numbers together and get a secret that nobody else can work out, even after watching every packet. This is TLS 1.3, the same that protects your bank, with one difference: here both sides show who they are, not only one.

The secret is made anew for each connection and then forgotten. So if someone records everything today and steals your key next year, the recording stays closed. This is called **forward secrecy**.

## The one weak moment

So a key cannot be faked. But how did you get Chidi's?

If from a link that Chidi sent you, all is well. If you typed `chidi`, the username server told you, and there lies the only moment in which you have to trust somebody. A server that was broken into could give you Mallory's key. Mallory connects to you as Chidi, and to Chidi as you, and passes everything on. Each line is perfectly sealed. It just ends at the wrong person.

```thread
You, Mallory, Chidi
You -> Mallory: Hello Chidi
Mallory: Reads it
Mallory -> Chidi: Hello Chidi
Chidi -> Mallory: Hi! All well?
Mallory -> You: Hi! All well?
```

No program can find this out alone. Two people can.

## The pattern and the digits

Press the shield, and Tincan shows a pattern and 30 digits. They are made from both public keys.

```flow
Sort: The two keys, the smaller one first. So both sides begin with the same.
Mix: SHA-256 over both, and then 10,000 times more.
Split: Six groups of five digits, and the same bytes make the pattern.
```

With Mallory in between, you see a number made from your key and Mallory's. Chidi sees one from Mallory's and Chidi's. They do not match.

![With nobody in between, you and Chidi see the same number. With Mallory in between there are two threads, and you and Chidi see different numbers.](drawings/mallory.excalidraw.svg)

Why ten thousand times? Mallory could make keys until the numbers happen to look alike. Each try now costs ten thousand times as much, while you wait a few thousandths of a second once.

Compare them in a call, where you know the voice, or side by side. Once is enough: Tincan remembers the key, and warns you if the name ever turns up with another.

## A letter that proves itself

A line proves who is speaking at the other end. In a [group](messages.md#in-a-group), though, Chidi hands you what Ben wrote. That is why each letter there has its own signature.

## Rules for strangers

Being able to reach you is not the same as being let in.

- Somebody you do not know can only ask. No message, file or call gets through before you press **Let in**.
- Eight can wait at once. The ninth hears nothing.
- If someone unknown comes through a relay, Tincan drops them without a word. An answer would tell them your IP address.

## What this does not cover

Keys protect what is on its way. They do not help against somebody who sits at your computer, or against a friend who shows your messages around. No app can.
