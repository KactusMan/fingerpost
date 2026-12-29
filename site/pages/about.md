---
title: About Fingerpost
description: Why Fingerpost exists, where the name comes from, how it is built, and who makes it.
---
# About Fingerpost

File Explorer does a lot of things well, but a few small gaps come up every day. Folders don't show their size. One open file can hold up a long copy. If you moved something this morning and have done ten other things since, there's no list to step back through.

Fingerpost is a file explorer that fills those gaps. It's an ordinary app that sits next to File Explorer, so you can use it when it helps and ignore it when it doesn't.

## The name

A fingerpost is a road sign with arms that point to each place. The logo has two of them, for where you've been and where you're going.

## The look

Folders have the colour, and everything else stays quiet. You can see the pictures or papers inside a folder, and give it a colour that it keeps wherever it appears. Folders are grey until you choose.

## How it's built

- The engine is written in Rust. It lists folders, adds up sizes, keeps the list of file names, and does the copying, moving and deleting.
- The window is plain HTML, CSS and JavaScript, shown with Tauri. It can't name a file to change. It can only point to things the engine has already listed.
- The demo on this website is the same window with a made-up laptop behind it.

## Who makes it

Fingerpost is made by [KactusMan](https://github.com/KactusMan), who also makes [Headroom](https://headroom-gilt.vercel.app), an app that explains what's filling a Windows drive. All of the [source code](https://github.com/KactusMan/fingerpost) is public, so you can check any of this yourself.
