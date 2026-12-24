# Security

What Tincan protects, how, and where it stops. Last reviewed on 24 December 2026.

## Who sees what

| Who | Sees | Never sees |
| --- | --- | --- |
| The person you are connected to | Your name, your IP addresses, what you send them | Anything you send to someone else |
| The username server (`server/`, on Cloudflare) | Your username, the public keys of your devices, when you are online, your IP address, and who asks to connect to whom | Your password, files, messages, calls, screens, your list of friends |
| The relays run by n0 | The IP addresses and keys of two devices that look for each other | Anything readable: a connection through a relay is encrypted before it gets there, and Tincan sends nothing of yours until a direct path is found |
| Someone on the same Wi-Fi | Your name, key and local address, unless **Hide on this network** is on | Anything readable |
| Someone who only knows your username | That it exists | Your key, your IP address, or whether you are online, until you let them in |

The server stores your username, a locked form of your password, the public keys of your devices, and when each was
added. For an hour it also keeps from which addresses someone tried to log in to an account. Requests to connect are
passed on in memory and never written down. Its logs are switched off.

## Your account

- Your device turns the password into a proof with Argon2id (64 MiB, 3 passes), with your username as the salt. Only the
  proof is sent, and the server stores a salted SHA-256 of it. Someone who steals the database has to do the slow
  part again for every guess at every account.
- Guessing online stops after 10 tries an hour from one address, and after 100 an hour in all. Someone who uses those up
  can keep you from logging in on a new device for an hour, but not from using the ones that are logged in.
- Logging in adds the key of a device to your account. The key itself never leaves the device, so your password lets
  someone answer to your username, but not read what you send or pose as a device your friends already know.
- A device that is logged in can set a new password, which logs out all others. There is no other way back into an
  account: the server has no email address of yours.

## Someone in the middle

Every connection is QUIC with TLS 1.3, and both sides prove who they are with their own Ed25519 key. That key is the
address: calling a friend and reaching someone else's device is not possible, whoever controls the network, the relay
or the server.

One moment is left. The first time you connect by **username**, the server says which key belongs to it, and a server
that was broken into could lie. Two things cover that:

- The shield button shows a pattern and 30 digits made from both keys. They are the same on both sides only when
  nobody is between you. Compare them once, while you see or hear each other. Tincan reminds you the first time.
- After that the key is remembered. If a friend's username shows up with another key, like that of a new phone or of
  someone who got their password, Tincan says so before you answer.

A **link** holds the key itself, so it needs no such check when it reached you safely.

## What strangers can do

- Nobody gets a message, a file or a call to you before you press **Let in**. At most eight can wait at once.
- Through a relay, a device you do not know is dropped before it gets any reply. Without that, knowing your key would be
  enough to learn your IP address.
- The server takes 60 requests a minute from one person, passes on 60 a minute to one person, and takes 30 connections a
  minute from one address. A request needs a signature made in the last minute for this server only.
- Asking for a username says the same whether its owner is online or not.

## What someone you let in can do

- Files are written only after you press **Save**, only inside the download folder, never over an existing file, and
  never more files or bytes than were offered. Names are cleaned of paths, reserved Windows names and characters that
  reverse text. Windows is told that they came from someone else.
- A group is as trusted as its members: any member can add someone, and everyone in a group connects to everyone.
- Being let in shows them your IP address. That is what a direct connection is.

## Known limits

- The key is a file only your account can read (`0600` on Linux and macOS, your profile on Windows). It is not encrypted
  with a password: whoever can use your account can be you.
- Builds are not signed. Windows warns about them, and Android has to uninstall one build before it takes the next.
- `cargo audit` finds no known vulnerability in the 900 or so dependencies. It does list crates nobody maintains any more
  and one, `heapless`, with unsound functions. All of them come with GPUI, iroh or postcard.
- This was a review by reading and testing, not by an outside firm.
