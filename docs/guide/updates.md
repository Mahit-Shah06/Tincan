# Updates

An update may replace the program on your computer, so it needs more care than anything else. Tincan takes one only if it is signed with a key that is neither on GitHub nor on the server.

## What could go wrong

Releases of Tincan are on GitHub. Suppose somebody steals the password to that account and puts up a file of their own. An app that simply takes the newest file would install it on every computer within hours.

So where the file comes from proves nothing. The proof has to travel with it.

![Whoever makes Tincan has the secret key, and puts the file and its seal on GitHub. Your Tincan gets both, and checks them with the public key. A thief with the GitHub password can swap the file, but cannot make a seal that fits it.](drawings/seal.excalidraw.svg)

## The seal

Each release has a small text file, `tincan.seal`.

```
9f2c…  a signature of everything below
tincan 1.5.0
4be1…  tincan-linux-x64.tar.gz
a07d…  tincan-windows-x64.exe
```

Each file is there with its SHA-256, a fingerprint that changes completely if one bit of the file does. The first line is an Ed25519 signature of the list. The key for it is on neither GitHub nor the server. The matching public key is built into every Tincan, in [`newer.rs`](../../core/src/newer.rs).

```thread
Tincan, GitHub
Tincan -> GitHub: Which version is the newest?
GitHub -> Tincan: 1.5.0
Tincan: Newer than mine. Show it, and wait for Update to be pressed
Tincan -> GitHub: The seal, please
Tincan: Does the signature fit? Does it say 1.5.0?
Tincan -> GitHub: Now the file
Tincan: Does the fingerprint fit? Then put it in place
```

The version is inside the signed list. Without it, somebody could hand you an old release that was signed properly and has a hole that is known by now.

## Changing the program while it runs

You cannot saw off the branch you sit on. Windows does not let a program overwrite its own file while it runs, but it does allow renaming.

```flow
Save: The new one is written beside the old one, as `.new`.
Step aside: The running one is renamed to `.old`.
Move in: The new one gets the name.
Start: The new Tincan opens, and removes `.old`.
```

If anything fails on the way, the old one gets its name back.

## Without being asked

On Windows and Linux there is a switch in the settings, **Update by itself**. It is off until you turn it on. With it, nobody has to press Update: Tincan gets the new version, checks it in just the same way and puts it in place. It does not restart on its own, so no call is cut off. The new one is there the next time you open Tincan, or at once when you press **Restart**.

## On other systems

On Android, Tincan gets the file, checks the seal and hands it to the phone. The phone checks the signature of the app again and asks you. On macOS it opens the page of the release, and you replace the app yourself.

## What GitHub learns

Tincan asks when it starts, every six hours, and when you press **Check for updates** in the settings. GitHub sees an IP address and nothing about you. If you set yourself to offline, it asks only when you press.

**What is new** opens the page of the release in your browser, with everything that changed.
