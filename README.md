# Tincan

Two cans and a string: files, chat, calls and screens go straight from one computer to another, with no server in the
middle.

![Everyone on a shelf, with strings to those who are connected](docs/home.png)

- **Files and folders** of any size. Drop them on someone, or into a conversation.
- **Messages**, while you are connected.
- **Calls and screens**, between two people or a whole group.
- **Friends and groups.** Friends are let in without asking.

## Get it

Every build of `main` is kept for a while on the [Actions page](https://github.com/SpreadSheets600/Tincan/actions):
open the newest one and take `tincan-windows-x64` or `tincan-linux-x64`. Windows warns about it, because it is not
signed. For `tincan-macos-arm64`, run the CI workflow by hand with the box for macOS ticked.

## Get to someone

People on the same network appear on the shelf by themselves. Pull the string onto them, or click them.

For anyone else, copy your link, send it to them, and have them paste it. That works when one of you can be reached from
outside. If neither of you can, both switch introductions on in the settings: public servers then help you find each
other, but nothing you send goes through them. [`docs/plan.md`](docs/plan.md) says more.

## Good to know

- Links hold your IP address and your key. Send yours only to people you trust.
- On Windows and X11, the pointer is not in the shared screen. The first screen is the one that is shared.
