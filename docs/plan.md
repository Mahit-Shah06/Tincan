# Plan

## What it is

A desktop app in Rust and GPUI. Two people connect directly, and then send files and folders, chat, call and share
their screens. No server of ours, and no accounts.

## Getting to each other

| Where the two are | How they connect |
| --- | --- |
| On the same network | They see each other by themselves (mDNS). Networks that keep devices apart, like many guest networks, prevent this |
| Apart, and one can be reached from outside | With a link. A router that opens a port by itself (UPnP, NAT-PMP, PCP), a port opened by hand, or IPv6 without a firewall |
| Apart, and neither can be reached | Only when both switch **introductions** on. It is off until then |

Introductions use the free public relays and address book of [iroh](https://docs.iroh.computer/concepts/relays). They
see both IP addresses and who looks for whom. Files, chat and calls never go through them: Tincan waits for a direct
connection, and hangs up if it is lost.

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
