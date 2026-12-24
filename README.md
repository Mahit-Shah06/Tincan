# Tincan

The tin that should have biscuits in it, and has a needle and thread. Files, chat, calls and screens go straight from
one device to another, on Windows, Linux, macOS and Android.

![Everyone as a patch sewn on cloth](docs/home.png)

- **Files and folders** of any size. Pause them, go on later, and they go on by themselves after a lost connection.
- **Messages**, while you are connected.
- **Calls**, between two people or a whole group, with a screen or a single window to show. Change it while you share.
- **Friends and groups.** Friends are let in without asking.
- **An account** with a username that stays yours, so people find you from anywhere, on all your devices.

## Get it

Every build of `main` is kept for a while on the [Actions page](https://github.com/SpreadSheets600/Tincan/actions):
open the newest one and take `tincan-windows-x64`, `tincan-linux-x64` or `tincan-android-arm64`. Windows and Android warn
about it, because it is not signed by a known company. On Android, uninstall the old one first. For
`tincan-macos-arm64`, run the CI workflow by hand with the box for macOS ticked.

## Get to someone

Type their username. They are asked, and when they let you in the two devices connect directly.

People on the same network appear by themselves. Press them to connect. A link, from the settings,
connects without a username or a server.

## Good to know

- The username server only introduces people. What you send never passes through it.
  [`docs/security.md`](docs/security.md) says who sees what.
- A few networks allow no direct connection at all, mostly mobile ones on both sides. Tincan then says so instead of
  sending your things through someone else.
- A paused file goes on as long as both have Tincan open. Closing it starts the file over.
- On Windows and X11, the pointer is not in what you share. On Wayland, the system chooses what can be shared.
- Android shows screens but does not share its own.
