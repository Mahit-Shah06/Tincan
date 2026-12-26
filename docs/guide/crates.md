# What it is made of

Rust programs are put together from crates, which are libraries that somebody else wrote and gave away. Here are the ones Tincan uses directly, what each does, and how.

## The language

**Rust** makes machine code, like C, and needs no runtime beside it. What sets it apart is the compiler. Each value has exactly one owner, and the compiler checks who may use it and for how long. Reading memory that was given back, or two threads writing to the same place, are the causes of most security holes in programs of this kind. In ordinary Rust they do not compile.

## The line

| Crate | What it does |
| --- | --- |
| `iroh` | Finds a path between two keys and keeps a QUIC connection on it |
| `iroh-mdns-address-lookup` | Finds others on the local network |
| `noq-proto` | The part of QUIC that decides how fast to send |
| `tokio-websockets`, `http` | The line to the username server |
| `bytes` | Pieces of memory that several can share without a copy |

**iroh** is the most important one. You give it a public key, and it gives you a sealed connection. In between it asks relays, tries addresses, punches through routers and changes the path when a better one appears. How that works is in [finding each other](connecting.md).

## Doing many things at once

| Crate | What it does |
| --- | --- |
| `tokio` | Runs thousands of small tasks on a few threads |
| `futures`, `n0-future` | Tools for things that are not finished yet |

A task in **tokio** is a function that can pause. When it has to wait for a packet, it steps aside, and the thread takes the next one. The system wakes tokio when the packet is there. So one thread can look after hundreds of connections, as long as nobody holds it up with heavy work.

## Packing and unpacking

| Crate | What it does |
| --- | --- |
| `serde` | Teaches Rust types how to be written down and read back |
| `postcard` | A very short binary form, for the [line](wire.md#one-message) |
| `serde_json` | JSON, for the disk and the server |
| `data-encoding` | Bytes as letters, for links and photos |

**serde** knows the types and no format. **postcard** and **serde_json** know a format and no types. Both meet in the middle, so one definition of a letter is enough for line and disk.

![A letter, a friend and a setting go into serde, and come out either as postcard for the line or as JSON for the disk. The types know no format, and the formats know no types.](drawings/serde.excalidraw.svg)

## Secrets

| Crate | What it does |
| --- | --- |
| `argon2` | Turns a password into a proof, slowly on purpose |
| `sha2` | SHA-256, for the safety number and updates |
| `blake3` | A very fast hash, for the marks of letters and files in groups |
| `getrandom` | Real random numbers from the system |

A **hash** turns data of any size into a short number. The same data always gives the same number, one changed letter gives a completely different one, and there is no way back. Three are here because they have different jobs. Argon2 should be slow, BLAKE3 should be fast, and SHA-256 is known everywhere, so the website can compute it as well.

The keys themselves, Ed25519, come with iroh.

## Sound

| Crate | What it does |
| --- | --- |
| `cpal` | One way to reach microphones and loudspeakers on each system |
| `opus` | Squeezes sound, and hides what was lost |
| `sonora` | Removes echo and steady noise, and evens out loudness |
| `dfn3_rs` | On computers, takes every other noise out of a voice, with the network DeepFilterNet3 |
| `wasapi` | On Windows, the sound of a single program |

The system calls **cpal** every few milliseconds and wants the next sound now. If the answer is late, you hear a crack. So in that moment nothing may be waited for: no disk, no network, no lock that somebody else holds for long. How the rest fits together is in [voice](voice.md).

## Pictures

| Crate | What it does |
| --- | --- |
| `xcap` | Records screens and windows |
| `openh264` | Encodes and decodes H.264 on any processor |
| `fast_image_resize` | Makes pictures smaller with the wide instructions of the processor |
| `windows` | Everything Windows itself offers, such as recording and encoding on the graphics card |
| `image` | Reads and writes PNG, JPEG, GIF, WebP and BMP |
| `libloading` | On Linux, opens the driver for encoding on the graphics card, if there is one |

## The window

| Crate | What it does |
| --- | --- |
| `gpui`, `gpui_platform` | Draws the window on the graphics card |
| `gpui-mobile` | The same on Android |
| `jiff` | Dates, times and time zones |
| `unicode-segmentation` | Knows where one letter ends. An emoji of a family is one, made of seven characters |
| `zbus` | On Linux, talks to the desktop about the icon by the clock |
| `tray-icon`, `windows-registry`, `raw-window-handle` | The small things only Windows needs |
| `android-activity`, `jni` | The way from Rust to Android and back |

## The small ones

`anyhow` carries errors with a sentence about what was being tried. `log` and `env_logger` write down what happened. `directories` knows where each system wants its files. `whoami` suggests a name the first time.

## The server and this site

The [username server](server.md) is TypeScript on Cloudflare Workers, and has no libraries at all while it runs. This website has none either. It is HTML that was finished before you came, plus one small script that sews.

## Trusting all this

Those bring others with them, about 900 in all. Nobody has read every line. What helps is that the exact version and fingerprint of each is written in `Cargo.lock`, so nothing changes unnoticed, and that `cargo audit` compares the list with known holes. The result is in the [security review](../security.md#known-limits).
