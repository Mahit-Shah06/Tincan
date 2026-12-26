# The username server

A key is a good address for a computer and a bad one for a person. The username server turns `chidi` into Chidi's key, and says who is online. It is small enough to read in an evening, and it never sees what you send.

## A desk, not a post office

Think of the desk in a hotel. You ask for Chidi, the clerk calls the room, and Chidi decides whether to come down. The clerk neither gives you the room number nor carries your bags.

The whole server is one file, [`index.ts`](../../server/src/index.ts). It runs on Cloudflare, next to this website.

## Asking for somebody

```thread
You, Server, Chidi
You -> Server: Knock for `chidi`
Server -> Chidi: This key, with this username, is knocking
Chidi: Reads your name and presses Let in
Chidi -> Server: Answer, with my key and my nearest relay
Server -> You: Here is the key, and where to find it
You -> Chidi: A straight line, and the server is out of it
```

If the name exists, the answer to you is the same whether Chidi is asleep, away, or looking at your name and thinking about it. So nobody can use the desk to watch when someone is at home.

Friends skip the question. Their Tincan knows your key already and answers by itself, which is how the green dots come about.

## Proving who you are

A Tincan that connects does not send a password. It signs a short line of text with its key.

```
tincan-desk/1 {host} {key} {time}
```

Each part is there for a reason. `host` stops one server from using your signature at another. `time` makes it useless a minute later. If your clock is wrong, the server says what time it is, and your Tincan signs again.

## Your password

A password is needed only to add a new device to your username. Even then it does not leave the device.

```flow
You type it: At least ten characters.
Your device works: Argon2id turns it into a proof. This takes 64 MB of memory on purpose.
The proof is sent: The server has no use for the password, and never gets it.
The server locks it: It mixes in 16 random bytes and keeps only a SHA-256 of the result.
```

The slow step is the point. You do it once. Someone who stole the database would have to do it for every guess at every account, and cannot speed it up much with graphics cards, because those are short of memory for each of their many cores.

## What it is built from

![Your computer reaches a Worker on Cloudflare, which checks your signature and opens your line to your own object. That object looks into the database, D1, and passes your knock to Chidi's object, which passes it to Chidi's computer.](drawings/desk.excalidraw.svg)

| Piece | What it does |
| --- | --- |
| Worker | Code that runs in the Cloudflare building nearest to you. It checks the signature and lets you in |
| Durable Object | One small object for each device, which holds its open line. To reach Chidi's laptop, the server writes to that object |
| D1 | The database. Two tables: accounts and devices |
| WebSocket | The line between Tincan and server. It stays open, so that a knock arrives at once |

One object for each device means there is no central list of everybody who is online. An object sleeps while nothing happens, and its line stays open, so an idle user costs almost nothing.

When you leave, your object tells those who were told that you came. That is why it remembers a few keys while you are online, and forgets them after.

## Where the relays are

When your line opens, the server also says which [relays](connecting.md#knocking-from-the-inside) are Tincan's own. Your Tincan writes the list down and uses it from then on, also after a restart without the server. Moving a relay takes one line in [`wrangler.jsonc`](../../server/wrangler.jsonc):

```json
"vars": { "RELAYS": ["https://relay.example.org"] }
```

`bun run deploy` in the folder `server` puts it in place. The lines of everybody close for a moment, open again, and bring the new list. An empty list sends everybody to the public relays.

A relay on the list must answer at `https://relay.example.org/ping`, which every iroh relay does. Tincan takes at most eight, and only real names with HTTPS. A relay cannot read what passes through it, whoever put it on the list.

## Limits

Anybody can write to a public server, so it counts.

- 30 new lines a minute from one address
- 200 questions a minute from one device
- 60 knocks a minute at one person's door
- 10 tries an hour at one password from one address, and 100 in all
- 8 devices for each account

Its logs are switched off. What it could still find out is in the [security review](../security.md#who-sees-what).

## Without it

Tincan works without the server. On your own network people find each other by themselves. A **link** beginning with `tincan:` holds a name, a key and a relay, so you can send it to a friend in any other way. Neither needs an account.
