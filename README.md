# <img src="ui/mark.svg" width="30" alt=""> Fingerpost

A file explorer for Windows that shows you what's in a folder before you open it, how big it is, and when
files were last used. It copies without stopping for one stuck file, and keeps a list of changes you can undo.

**[Try it in your browser](https://fingerpost-psi.vercel.app)** · **[Download for Windows](https://github.com/KactusMan/fingerpost/releases/latest/download/Fingerpost-setup.exe)** (Windows 10 and 11)

![The Documents folder in Fingerpost, on a made-up laptop](site/img/documents-light.webp)

Built in Rust, with a small Tauri window. The installer isn't signed, so Windows shows a warning the first time.

## What it does

| | |
| --- | --- |
| **Look inside** | Folders show the pictures or papers they hold. Press Space for more, including the biggest file |
| **Folder sizes** | Every folder shows its size, and you can sort by it |
| **Find** | Results as you type part of a name, narrowed by type, size and how long ago things were used |
| **Copy and move** | A file that is open elsewhere is listed at the end with **Try again**; the rest carry on |
| **Undo** | Moves, copies, renames, new folders and deletes, newest first, until you close the app |
| **Folder notes** | What AppData, Windows and similar folders are for, and whether to leave them alone |
| **Side by side** | Two folders next to each other, to copy or move things across |
| **Tabs, pins and colours** | Keep several folders open, pin the ones you use, and give them a colour |

## How it keeps your files safe

- **Deleted files go to the Recycle Bin.** So does anything you choose to replace.
- **It asks before changing something risky,** such as a folder that Windows or your programs depend on.
- **The window can't name a file to change.** It sends item numbers the engine gave it, never paths. Typing a path only
  ever opens a folder. [`API.md`](API.md) lists everything the window can ask for.
- **Fingerpost sends nothing anywhere.** It has no networking code, telemetry or account. The list of file names is kept
  in memory and is gone when you close the app.

## Limits

- It doesn't replace the desktop, the taskbar, or the Open and Save windows inside other programs. Windows gives other
  apps no supported way to do that.
- Win+E still opens File Explorer.
- Right-click entries added by other programs, such as 7-Zip or Git, aren't shown.
- It finds files by name, not by the words inside them.
- "Last used" comes from dates Windows keeps. If Windows isn't recording them, the date a file last changed is shown.
- Putting back a deleted file works until the Recycle Bin is emptied.

## Build

Needs Rust (stable) and the [Tauri prerequisites](https://tauri.app/start/prerequisites/).

```powershell
cargo test -p fingerpost-core      # the engine's tests
cargo run --release -p fingerpost  # run the app
```

The website needs Node 22:

```powershell
npm ci
npm test
npm run build                      # writes public/
npm run serve                      # http://localhost:4823
```

With the site being served and Chrome open with `--headless --remote-debugging-port=9333`,
`node tools/drive.mjs . tools/smoke.mjs` walks through the whole interface, and `tools/shots.mjs` makes the pictures again.

## Layout

```
core/    the engine: listing, sizes, the list of names, copying, moving, undo (no UI)
app/     the Tauri shell: commands and window setup
ui/      the interface: plain HTML, CSS and JavaScript, no build step
         demo.js stands in for the engine on the website
site/    the website; tools/build-site.mjs adds the interface to it, running on a made-up laptop
tools/   builds, plus scripts that drive the real window for testing
```

## The look

A fingerpost is a road sign with arms that point to each place. The folders have the colour, and everything else stays
quiet. The site's address is set once, at the top of [`tools/build-site.mjs`](tools/build-site.mjs).

Typeface: [Figtree](https://github.com/erikdkennedy/figtree), SIL Open Font License. The photographs on the website are
from Unsplash and credited in its footer. From the same maker: [Headroom](https://github.com/KactusMan/headroom), which
explains what's filling a Windows drive.
