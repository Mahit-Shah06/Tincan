# Finding each other

Two computers in two homes cannot simply call each other: their routers are in the way. Tincan asks a relay to introduce them, both knock from the inside at the same moment, and a straight path opens. If that fails, the relay passes sealed packets on.

## Why it is hard

Your computer does not have an address on the internet. Your **router** does. When you open a page, the router writes down "this computer asked that server", so that it knows whom to give the answer to. A packet that nobody asked for has no such note, and is thrown away.

That protects you. It also means that two people who both sit behind routers are like two people in houses whose doors only open from the inside.

## Knocking from the inside

The way out is called **hole punching**. If both send a packet to each other at about the same time, each router notes that its own computer was the one who asked. Each then takes the other's packet for an answer, and lets it in.

![Two houses, each with a router in its wall, and a relay above. First both computers ask the relay where the other is. Then both knock at the same moment. Then a straight line runs between the routers.](drawings/knock.excalidraw.svg)

The same again, packet by packet:

```thread
You, Relay, Chidi
You -> Relay: I am here. Which address do you see me at?
Chidi -> Relay: I am here too
Relay -> You: Chidi is at this address
Relay -> Chidi: Somebody is at that address
You -> Chidi: Knock. It is lost, but my router now expects Chidi
Chidi -> You: Knock. My router lets this in
You -> Chidi: From here on, straight
```

The relay is needed for the introduction only. Relays are run by n0, who make the library [iroh](https://github.com/n0-computer/iroh) that does all of this for Tincan. They see two addresses and sealed packets.

## Three ways to arrive

![Two tins in one house with a thread between them. Two tins in two houses with a thread between the houses. Two tins in two houses whose thread goes up to a relay and down again.](drawings/ways.excalidraw.svg)

1. **On the same network.** Tincan calls out "I am here" on the local network with a method called mDNS, the one that printers use. Two that hear each other connect at once, without the internet.
2. **Straight, through two routers.** The knocking above.
3. **Through a relay.** Some networks, in offices and on some phones, use a new door for every address you talk to. Then no knock ever fits. After 5 seconds Tincan stops insisting and goes through the relay, while both sides keep trying for a straight path.

You always see which one it is, beside the name of the person. [`node.rs`](../../core/src/node.rs) looks at the path every two seconds, because it can change in the middle of a call. A laptop leaves the Wi-Fi, the line moves to the phone's network, and nobody has to reconnect.

## How good is the line

The same look measures three things: how long a packet takes to come back, how many are lost, and which path is in use. They become the bars you see.

| Bars | Way there and back | Lost |
| --- | --- | --- |
| Four | under 100 ms | under 2 % |
| Three | under 200 ms | under 5 % |
| Two | under 400 ms | under 10 % |
| One | anything worse | |

A line is called **weak** when 5 % or more is lost, or when it answers 150 ms slower than it did at its best. The second one matters more than it seems. A line that suddenly gets slower is a line where packets are queueing, and it will soon drop some. [Voice](voice.md), [screens](screens.md) and [files](files.md) all step back when that happens. It stays weak for five more looks, so that it does not flicker.

## The line itself

What runs over the path is **QUIC**, the protocol under modern web pages. Three things make it right for this.

- **Many streams in one line.** Older connections deliver everything in one order, so one lost packet of a film holds up your message too. In QUIC every stream waits only for itself.
- **Packets that may be lost.** Voice should not be sent again: by then the moment has passed. QUIC has **datagrams** for that, beside the streams that must arrive whole.
- **Sealed from the first byte.** TLS 1.3 is part of it. There is no unsealed QUIC.

How fast to send is a question of its own. The old way speeds up until packets get lost, which fills every queue on the path and ruins a call. Tincan uses **BBR**, which measures how much the line carries and how quick it is when empty, and stays near that point.

## When both call at once

Two friends press Connect in the same second. Now there are two lines, and one is too many. Both sides compare the two public keys, and by the same rule both keep the same line. Nobody has to ask the other.

## Online is not connected

A friend with a green dot is online. That does not mean there is a line between you. A line is made when somebody presses **Connect**, calls, or sends a file.

There is one quiet exception. When a message has been waiting for someone, two Tincans that know each other meet for a moment to hand it over, and leave after a minute without use.

## When the line drops

Tincan tries again every 2 seconds. A call survives a short gap and is given up after 45 seconds. Files go on where they stopped. When a laptop wakes up, Tincan notices that the clock has jumped, and looks at all its networks afresh.
