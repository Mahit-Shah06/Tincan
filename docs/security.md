# Security

What Tincan protects, how, and where it stops. Last reviewed on 25 December 2026.

## Who sees what

| Who | Sees | Never sees |
| --- | --- | --- |
| The person you are connected to | Your name, your IP addresses, what you send them, and your status if you are friends | Anything you send to someone else |
| The username server (`server/`, on Cloudflare) | Your username, name, line and photo, the public keys of your devices, when you are online, your IP address, and whose devices look for whom | Your password, files, messages, calls, screens |
| Tincan's own relay, and the public ones run by n0 | The IP addresses and keys of two devices that look for each other. When their networks allow no direct path, also when and how much they send | Anything readable: messages, files, calls and screens are encrypted on your device, and only the other person can open them |
| A relay that you or a friend runs | The same as Tincan's own | The same |
| GitHub | Your IP address, when Tincan starts and every six hours, to ask which version is the newest, and when Tincan gets an update | Who you are: nothing else is sent, and nothing at all while you are set to be offline |
| A website that somebody sends you a link to | Your IP address, and that the link was shown, once you see the message. Nothing with **Show what links lead to** off, or while you are set to be offline | Who you are, who sent it, and anything else in the chat |
| Someone on the same Wi-Fi | Your name, key and local address, unless **Hide on this network** is on | Anything readable |
| Someone who only knows your username | Your name, your line and your photo | Your key, your IP address, or whether you are online, until you let them in |

The server stores your username, a locked form of your password, your name, line and photo, the public keys of your
devices, and when each was added. For an hour it also keeps from which addresses someone tried to log in to an account.
While a device is online, the server remembers which keys were told so, to tell them when it leaves. It has no list of your
friends, but whoever runs it could work one out from who looks for whom. Requests to connect are passed on in memory and
never written down. Its logs are switched off.

## Online and connected

Friends, members of your groups and your own devices see that you are online. Nobody else does: Tincan does not answer
them. Being online connects nobody. A connection begins when one of two friends, or of your own devices, presses
**Connect**, calls or sends files, and ends when either presses **Disconnect**. In between, two Tincans that know each other connect for a moment by
themselves only to hand over a message that waited, to catch up a group, or to tell a friend your status.

## What is kept

Messages, and where files were saved, are kept on each device in files only your account can read, not encrypted with a
password. **Clear the chat** removes them on yours, not on theirs. **Delete for everyone** also removes your message from
their devices when Tincan runs there next, but nobody can take back what was already read or copied. A message for a friend who is away waits on your
device, never on the server. So does a file: Tincan remembers where it is on your disk, and sends it from there. A
picture you paste and what you say in a voice message are kept beside your messages, and go when you clear the chat.

## Keys inside games

On Windows, Tincan asks the system whether the keys you chose for talking, muting and hearing nobody are down, and only
during a call. When one of them is pressed, it also asks for Shift, Ctrl and Alt. It does not look at any other key,
except in the moment you choose one. It puts nothing into games.

## Your account

- Your device turns the password into a proof with Argon2id (64 MiB, 3 passes), with your username as the salt. Only the
  proof is sent, and the server stores a salted SHA-256 of it. Someone who steals the database has to do the slow
  part again for every guess at every account.
- Guessing online stops after 10 tries an hour from one address, and after 100 an hour in all. Someone who uses those up
  can keep you from logging in on a new device for an hour, but not from using the ones that are logged in.
- Logging in adds the key of a device to your account. The key itself never leaves the device, so your password lets
  someone answer to your username, but not read what you send or pose as a device your friends already know.
- Devices that are logged in to your account connect to each other without asking, and save each other's files. So your
  password opens your own devices to whoever knows it. A server that was broken into could claim that a strange device
  is yours, too. If a device you do not own appears among yours, log out, and change your password from one you trust.
- A device that is logged in can set a new password, which logs out all others and removes them from its friends. There is no other way back into an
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

- Except for your own devices, nobody gets a message, a file or a call to you before you press **Let in**. At most eight can wait at once.
- Through a relay, a device you do not know is dropped before it gets any reply. Without that, knowing your key would be
  enough to learn your IP address.
- No other person can send you to a relay of their choice. Tincan uses the ones that the username server lists, the public
  ones, your own, and the one that a person you were connected to named over that connection. Whoever runs the server
  chooses its list, and so could learn from a relay on it what every relay sees.
- The server takes 200 requests a minute from one device, passes on 60 a minute to one person, and takes 30 connections a
  minute from one address. A request needs a signature made in the last minute for this server only.
- Asking for a username says the same whether its owner is online or not.

## What someone you let in can do

- Files of someone who is not a friend are written only after you press **Save**. Files are written only inside the
  download folder, never over an existing file, and never more files or bytes than were offered. Names are cleaned of paths, reserved Windows names and characters that
  reverse text. Windows is told that they came from someone else.
- **Open** hands a file to the app you use for its kind. Kinds that can run something, like programs, scripts, shortcuts
  and documents with macros, only get **Show in folder**, and so do files without a kind.
- Files of a friend are saved without asking, because you both said yes to being friends. There is no limit, so a friend
  can fill the disk. You can switch it off for one friend or for a list, and be asked again.
- A group is as trusted as its members: any member can add someone, and pass on what was written and sent since that
  person joined. Every message is signed by who wrote it, so nobody can change it or make one up on the way.
- Being let in shows them your IP address, also when a relay is used, because both devices keep trying to reach each
  other directly.

## Updates

On Windows and Linux, a new version is installed without asking, unless you switch off **Update by itself**. Then, and on
Android, nothing is installed before you press **Update**. Either way, Tincan gets a list of the files in that version and their SHA-256,
and takes it only if it is signed with a key that is on neither GitHub nor the server. The file has to match the list, and
the version has to be newer than yours. So someone who breaks into the GitHub account can offer a file on the page, but not
put it on a computer through an update. On Android the phone also checks that the app is signed like the one you have.

## Known limits

- The key is a file only your account can read (`0600` on Linux and macOS, your profile on Windows). It is not encrypted
  with a password: whoever can use your account can be you.
- Windows and macOS warn about Tincan, because no company vouches for it. The Android app is signed with a key of its own.
- `cargo audit` finds no known vulnerability in the 900 or so dependencies. It does list crates nobody maintains any more
  and one, `heapless`, with unsound functions. All of them come with GPUI, iroh or postcard.
- This was a review by reading and testing, not by an outside firm.
