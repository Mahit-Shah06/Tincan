# How it works

Tincan sends files, messages, calls and screens straight from one computer to another. This guide says how, in plain words first and in detail after. You need to know nothing before you start.

## The idea

Two tins and a string make a telephone. You talk into one tin, the string shakes, and the other tin talks. There is no telephone company, because there is nothing for one to do.

Most apps do have a company in the middle. A picture for the person beside you goes to a building far away, is stored there, and comes back. That is convenient: the building is always awake. But somebody owns it, somebody can look inside, and somebody decides how large your file may be.

Tincan is the string. Your computer finds the other one, ties a line to it, and everything goes over that line. When a network allows no line, a relay passes on sealed packets that it cannot read.

```thread
Your Tincan, Their Tincan
Your Tincan -> Their Tincan: Can you hear me?
Their Tincan -> Your Tincan: Yes. Send the file.
Your Tincan -> Their Tincan: The file, a megabyte at a time
Their Tincan: Checked and saved
```

## What that costs

A choice like this is a trade, and it is fair to say what you give up.

- **Nobody holds things for you.** A message for a friend who is away waits on your computer. It arrives when you are both online, not before.
- **They learn your IP address.** A straight line needs two ends, and each end sees where the other is.
- **Losing a device loses what was on it.** There is no copy anywhere else, unless a friend still has it.

## Words you will meet

| Word | What it means here |
| --- | --- |
| Peer | The Tincan at the other end of a line. Neither side is the boss |
| Key | A very large secret number. Whoever has it can prove who they are |
| Public key | The half of a key that everybody may see. In Tincan it is also your address |
| Packet | A small parcel of data. The internet cuts everything into parcels of at most about 1,500 bytes |
| Relay | A computer that passes sealed packets on between two that cannot reach each other |
| Username server | The one small server of Tincan. It turns a name like `chidi` into a key |
| Hub | The part of Tincan that decides everything |
| Crate | A Rust library. Tincan is built on about 900 of them, most of them tiny |

## Where to go

- For the big picture, read [the parts of Tincan](architecture.md).
- To see how two computers behind two routers find each other, read [finding each other](connecting.md). It is the hardest thing Tincan does.
- For what happens to a file, a message, your voice or your screen, there are chapters on [files](files.md), [messages](messages.md), [voice](voice.md) and [screens](screens.md).
- To know what is safe and what is not, read [who you can trust](trust.md), and then the full [security review](../security.md).
- For the libraries and what each one does, read [what it is made of](crates.md).

Every chapter ends its claims in the code. When a sentence names a file, the link opens that file.
