# Plan

## What it is

An app in Rust and GPUI for computers and Android. Two people connect directly, and then send files and folders, chat,
call and share their screens. A small server knows usernames and profiles, says who is online and passes on who wants to
connect, and nothing else.

## Getting to each other

| Where the two are | How they connect |
| --- | --- |
| On the same network | They see each other by themselves (mDNS). Networks that keep devices apart, like many guest networks, prevent this |
| Apart, both online | With a username. The server asks the other person, and a relay carries the packets until both routers let the other one in, or for as long as they do not |
| Apart, without the server | With a link, when one of them can be reached from outside |

The relay is Tincan's own, which the username server names when a device comes online, so it can change without an
update. When it does not answer, the nearest of the free public ones of
[iroh](https://docs.iroh.computer/concepts/relays) takes its place. Tincan waits five seconds for
a direct connection. Without one it goes on through a relay, says **Through a relay** in the chat, with its region and
delay in the details, and moves to a direct path as soon as there is one. The public relays are shared by many and let about 50
KB a second through (measured in December 2026). A screen shared through a public one stays small and coarse, and sound
takes half the usual room or less, so that voices get through. Whoever has a direct path gets a picture and sound of
their own, as good as that path allows.

Someone can add a relay of their own in the settings. When it is the nearest, they wait for others there, and it carries
as much as a direct path. Friends learn its address the first time they are connected. Until then, and for versions
that know only the public relays, the server names a public one to meet at. The same goes for Tincan's own: an answer
names a public relay for everyone, and Tincan's own beside it for those that know it.

[`security.md`](security.md) says who sees what.

## The server

A Worker, D1 tables of accounts and their devices, and a Durable Object for each device that is online. A device proves its key with a
signature and keeps a WebSocket open.

| From a device | To a device |
| --- | --- |
| It comes online | `in`, with its username and the list of Tincan's own relays |
| `join` with a new username, or `enter` with one you have | `welcome`, or `taken`, `wrong` or `locked` |
| `renew` the password | `renewed`, and the other devices are logged out |
| `leave` the account | `in`, without a username |
| `who` has a username, `profile` to change your own | `who`, or `nobody` |
| `knock` on a username or a key, or only `look` | `knocked` or `nobody`, and `knock` for the other one |
| `answer` with a public relay to meet at, and Tincan's own if it is there | `answered` for the one who knocked, and `settled` for your other devices |
| It goes offline | `gone` for everyone it had answered |

A username stays with its account. Each device keeps a key of its own, and the account lists the keys of up to eight
devices. A knock on a username reaches all of them, and the first to answer is connected.

Friends answer a `look` by themselves, so opening Tincan is enough to see who is online. Nobody is connected by it.
Only a waiting message or a group to catch up makes two Tincans connect on their own, quietly, for a minute at most.

## Messages and groups

Every message is signed by its writer and kept on the devices it reached. When two members of a group meet, each says
what it has, and the other sends what is missing, from the moment that member joined. Files in a group come from
whoever has them, and are checked against the digest the sender signed.

A reply, a reaction, a change and a deletion are messages too, so they reach whoever was away in the same way. Only the
writer of a message can change or delete it. A deleted message leaves the disk of everyone who hears about it, and they
remember only its number, so nobody hands it out again.

## Pausing

The receiver counts the bytes it has passed on to the disk. Going on means asking for the stream from there, so a pause
and a lost connection are the same thing. A file that changed in between stops with a message instead of arriving mixed.

## Friends

Your status goes from you to your friends, not to the server: at once to whoever is connected, and with a short quiet
visit to whoever is online. A friend who comes online is told only when it is something other than online. Nicknames
never leave the device.

Two people become friends when both say so: one by adding the other's username, the other by letting them in as a
friend. Devices of one account are friends of each other by themselves. Friends are let in without asking, and their files are saved without
asking. Lists put friends together, with one switch for all of them to be asked again.
Groups hold eight people at most, because everyone is connected to everyone.

A call in a group is a room. Whoever is in it says so to every member who is online, or comes online later, and a room
with nobody in it is gone.

## Speed

iroh sent 1 GB from disk to disk at 245 to 454 MB/s between two processes on one laptop. Gigabit Ethernet carries 125.
Reading, sending and writing overlap, in pieces of 1 MiB.

## Order

1. Connecting, files, chat, friends, groups
2. The window
3. Calls: Opus, 20 ms at a time, or 40 on a weak line, in datagrams. Silence is not sent
4. Screens: H.264, newest picture first, as sharp as the line allows or up to 60 a second. They start at 2 Mbit/s, fall
   to what the line was seen to carry, 150 kbit/s at the least, and climb back one step at a time
5. Android, with `gpui-mobile`

## Left out

Messages kept on the server, a list of everyone, video from a camera, sharing the screen of a phone.
