# Plan

## What it is

An app in Rust and GPUI for computers and Android. Two people connect directly, and then send files and folders, chat,
call and share their screens. A small server knows usernames and passes on who wants to connect, and nothing else.

## Getting to each other

| Where the two are | How they connect |
| --- | --- |
| On the same network | They see each other by themselves (mDNS). Networks that keep devices apart, like many guest networks, prevent this |
| Apart, both online | With a username. The server asks the other person, and a relay carries the first packets until both routers let the other one in |
| Apart, without the server | With a link, when one of them can be reached from outside |

The relays are the free public ones of [iroh](https://docs.iroh.computer/concepts/relays). Files, chat and calls never go
through them: Tincan waits for a direct connection, and hangs up if it is lost. [`security.md`](security.md) says who
sees what.

## The server

A Worker, D1 tables of accounts and their devices, and a Durable Object for each device that is online. A device proves its key with a
signature and keeps a WebSocket open.

| From a device | To a device |
| --- | --- |
| `join` with a new username, or `enter` with one you have | `welcome`, or `taken`, `wrong` or `locked` |
| `renew` the password | `renewed`, and the other devices are logged out |
| `leave` the account | `in`, without a username |
| `knock` on a username or a key | `knocked` or `nobody`, and `knock` for the other one |
| `answer` with a relay to meet at | `answered` for the one who knocked, who then connects |

A username stays with its account. Each device keeps a key of its own, and the account lists the keys of up to eight
devices. A knock on a username reaches all of them, and the first to answer is connected.

Friends answer each other by themselves, so opening Tincan is enough to be connected again.

## Pausing

The receiver counts the bytes it has passed on to the disk. Going on means asking for the stream from there, so a pause
and a lost connection are the same thing. A file that changed in between stops with a message instead of arriving mixed.

## Friends

Two people become friends when both say so. Friends are let in without asking, and Tincan looks for them by itself.
Groups hold eight people at most, because everyone is connected to everyone.

## Speed

iroh sent 1 GB from disk to disk at 245 to 454 MB/s between two processes on one laptop. Gigabit Ethernet carries 125.
Reading, sending and writing overlap, in pieces of 1 MiB.

## Order

1. Connecting, files, chat, friends, groups
2. The window
3. Calls: Opus, 20 ms at a time, in datagrams
4. Screens: H.264, newest picture first
5. Android, with `gpui-mobile`

## Left out

Messages for someone who is not there, a history of chats, a list of everyone, video from a camera.
