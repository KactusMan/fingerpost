# Fingerpost, a free file explorer for Windows

Fingerpost is a free file explorer for Windows. It shows what's in a folder before you open it, how big every folder is, and when files were last used. You can find them by typing part of a name, and undo what you change.

- Download: https://github.com/KactusMan/fingerpost/releases/latest/download/Fingerpost-setup.exe (Windows 10 and 11)
- Try it in a browser on a made-up laptop: {{SITE}}/app/
- Source code: https://github.com/KactusMan/fingerpost
- Price: free

## What it does

- **Folder sizes.** Every folder shows its size, and you can sort by it. File Explorer leaves that column blank for folders.
- **Copying that carries on.** If one file is open in another program, the rest still goes through. What was missed is listed at the end, with a button to try again.
- **Undo, with a list.** Moves, copies, renames and deletes are listed newest first, and each can be taken back. The list lasts until you close the app.
- **Look inside.** See a folder's pictures, how many files it holds and which is the biggest, without opening it.
- **Last used.** Files show when they were last used, as well as when they changed.
- **Folder notes.** Folders such as AppData and Windows say what they're for, and whether to leave them alone.
- **Find files.** Results appear as you type part of a name. You can narrow them by type, size and how long ago they were used.
- **Side by side.** Two folders next to each other, to copy or move things across.

## What it can't do

- It doesn't replace the desktop or the taskbar. Windows doesn't let other apps do that.
- When another program asks you to open or save a file, you still see Windows' own window.
- Win+E still opens File Explorer.
- Right-click entries added by other programs, such as 7-Zip, don't appear in it.
- It finds files by name. It doesn't search the words inside them.

## How it keeps your files safe

- Deleted files go to the Recycle Bin.
- If a name is already taken, you choose to keep both, skip or replace. A replaced file goes to the Recycle Bin too.
- It asks first when you're about to change something Windows or your programs depend on.
- The window can't name a file to change. It can only point to things the engine has already listed.

## Questions

**Why does Windows warn about the installer?** It isn't signed with a paid certificate. Choose "More info", then "Run anyway", or build it from source.

**Does it send anything anywhere?** No. There is no account and no tracking, and file names never leave the PC.

**Does it delete File Explorer?** No. File Explorer stays where it is and keeps working. You can use both.

**How does it know when a file was last used?** From the dates Windows keeps for each file. If Windows isn't recording them, Fingerpost shows when the file last changed instead.

## More

- [About]({{SITE}}/about)
- [Contact]({{SITE}}/contact)
- [Privacy]({{SITE}}/privacy)
- [Guide for AI agents]({{SITE}}/llms.txt)
- [Headroom](https://headroom-gilt.vercel.app), a separate app from the same maker that explains what's filling a Windows drive
