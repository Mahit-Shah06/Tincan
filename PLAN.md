# Plan for 1.0.0

Everything small and medium from the list of ideas, and the work that makes the app lighter. Each part says what the
obvious way would be, and the better way that was chosen.

Two rules hold for all of it:

- **Nothing changes in what two Tincans say to each other.** 1.0.0 talks to 0.3 and 0.4, so nobody has to update on the
  same evening.
- **No new dependencies.** Everything below fits on what is already in the app.

## Lighter

| Part | Obvious way | Better way |
| --- | --- | --- |
| Disk | Write and sync inside the one task that also handles calls | One thread writes. A newer write of the same file replaces the older one before it reaches the disk. Quitting waits until it is empty |
| History | Give the window every message at the start | The newest of each chat first, older ones when you scroll up |
| Drawing | Draw the whole window for every frame of a screen | Chat, list and call are panes of their own. A frame of video redraws only the video, and a video nobody can see is not drawn |
| Watching a screen | Decode on the processor | The graphics card decodes on Windows, and the processor takes over when it cannot |
| Voice | Always hold three packets back | Hold back as little as the line allows, more when packets come late, less again when it is calm |

## Chat

- **Several lines.** Shift and Enter makes a new line, and the field grows up to a limit. The same field everywhere,
  with one switch, instead of a second editor.
- **Pasting pictures and files.** What you paste waits above the field and goes with Enter, as a file like any other.
- **Links.** Only `http` and `https`, found when a message is drawn, so nothing about messages on disk changes.
- **Search.** The messages are in memory already, so a search looks through them there. No index to build or keep.
  Clicking a result loads the history back to it.
- **Voice messages.** A small Ogg Opus file sent as a file: older versions get something every player opens. Up to five
  minutes, and not while you are in a call.
- **Muting.** One friend or group makes no sound and shows no notice. A direct call still rings.

## Files

- **Going on after a restart.** Each transfer keeps a small journal: what it is, and how far the data is surely on the
  disk. The check the two sides already do when a line drops does the rest, so a wrong start is found and never glued on.
- **Waiting for someone.** A file for a friend who is away stays in the list as "goes when they are online" and is
  offered by itself once they are. The file stays on your computer until then: nothing goes through a server.
- Files in groups start over after a restart, as before. They come from whoever has them, so there is no one place to
  go on from.

## Calls

- **A short drop does not end a call.** You stay in it, it says that it is reconnecting, and it tries again every two
  seconds for 45 seconds. Hanging up on purpose still ends it at once.

## Knowing about a new version

- Once at the start and once a day, the app asks GitHub which release is the newest, and shows a strip with a button
  when there is one. No account, no identifier, and not at all while you are set to be offline.
- **Later:** updating inside the app. The builds are not signed yet, and an app that replaces itself with an unsigned
  file is a door for whoever gets hold of the account that publishes it. Signing comes first.

## Not now

Game clips, sharing the screen of a phone, and cameras. Each is a release of its own.

## Order

1. Disk, history and search in the core
2. Files that wait and go on, then calls that come back
3. Voice: the buffer, then voice messages
4. Muting and the check for a new version
5. Watching screens on the graphics card
6. The window: panes, the field, links, pictures, search
7. Tests, one full build, screenshots, README, release
