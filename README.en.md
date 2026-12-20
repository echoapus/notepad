# HamsterNut

English | [繁體中文](README.md)

HamsterNut is a Markdown notes app for macOS and iOS/iPadOS. Every note is a `.md` file in a folder you own, and you can sync between devices through your own WebDAV storage.

> [!WARNING]
> **Early version (0.1.1-Beta)**: the macOS app is being tested on real hardware. The iOS app has only been compiled and has not been fully tested on a device. Windows development resumed on 2026-12-20, and the Windows app has not been fully tested. Release 0.1.1-Beta contains the macOS app only. Back up your notes and try the app on a copy.

## Why I made this app

- **Notes should be my own files.** I don't want my writing tied to one app or a proprietary format. If I stop using HamsterNut one day, my notes are still plain text that any editor can open.
- **Sync should use my own storage.** I want to keep notes on a WebDAV server I choose, without depending on a notes company's cloud or a subscription.
- **Existing apps are too complicated.** I just want to write notes comfortably, plus a simple Kanban board.

## What it does

- **Write**: edit Markdown directly, with syntax highlighting and formatting shortcuts. Switch to the preview with one click. Images, code blocks and Mermaid diagrams are supported.
- **Organize and find**: notebooks, pinned notes, full-text search, `[[note links]]` and backlinks.
- **Kanban**: arrange work in columns and cards. Underneath, a board is still an ordinary Markdown note.
- **Calendar and daily notes**: find a day's notes by date.
- **Export**: save a note as HTML or PDF.
- **Back up** (macOS): save all notes and images as one ZIP in `Settings → Notes Folder`. To restore, unzip it and pick that folder with `Change Location…`.

Features differ slightly between platforms. For example, iOS also has to-do lists and a widget.

## How it works

**One note is one file.** Notes live in a single folder, called the vault. On macOS you choose where it is; on iOS it is the app's `Documents/Notes` folder. The title, creation time and notebook are stored at the top of the file:

```markdown
---
title: Weekend plans
created: 2026-12-20T09:30:00+08:00
---

- [ ] Buy coffee beans
```

The filename is an ID that never changes, so renaming a note or moving it to another notebook does not move the file.

**A Kanban board is a note too.** With `kanban: true` at the top of the file, each `##` heading becomes a column and each `- [ ]` item becomes a card. Dragging a card edits that text.

**Search uses a local index.** The app keeps a separate SQLite index to make search fast. It is only a copy and can be rebuilt from the note files.

**Sync merges instead of overwriting.** The app remembers the last synced version and compares what changed on each device:

1. Changes in different places are merged automatically.
2. If both devices changed the same passage, a conflict copy is saved so both versions are kept.
3. If more files are missing than the limits you set, sync stops and asks whether to restore or delete them.

Deleted notes go to the trash first and stay there for 30 days. macOS can also sync with a local folder instead. WebDAV passwords are stored in the system keychain. There is no end-to-end encryption yet, so notes on the server are ordinary text files.

**The core is written once.** Saving, search, merging and sync all live in a shared Rust core. The macOS and iOS interfaces are built with SwiftUI.

## What's in the folder

For example, a vault named `MyNotes`:

```text
MyNotes/
├── 01JE8Z3KXQ7M2T5V9B4N6R8WCD.md      A note
├── 01JE9A0B1C2D3E4F5G6H7J8K9M.md      Boards, daily notes and to-do lists are .md too
├── Work/                              A folder you made yourself (optional)
│   └── 01JE7X….md
├── assets/                            Images used in notes
│   └── 01JE8Z3KXQ7M2T5V9B4N6R8WCD/    One folder per note, named by note ID
│       └── 01JE8Z5P….png
├── .notebooks/                        Notebooks, one file per name
│   └── 01JF3K2M4N6P8Q0R2S4T6V8W0X.md
├── .trash/                            Trash
│   ├── 01JE7Y….md                     A deleted note
│   ├── 01JE7Y….meta                   Its original location and deletion time
│   └── assets/01JE7Y…/                Its images
└── .notepad/                          The app's internal data, never synced
    ├── index.sqlite                   Search index
    └── base/                          Last synced versions, compared when merging
```

- **What syncs**: notes, `assets/`, `.notebooks/` and `.trash/`. `.notepad/` stays on this device.
- **Notebooks are not folders**: the `notebook` field at the top of a note says which notebook it belongs to. Notes created in the app go in the top level; `.md` files in folders you make yourself are listed too.
- **Can't see the folders starting with `.`?** They are hidden by default. Press `⌘⇧.` in Finder to show them.
- **Don't edit `.notepad/` by hand**: the app rebuilds it if you delete it, but sync loses its point of comparison. On the next sync, notes that differ between the two sides get a conflict copy.

## Install

- **macOS 14+ (Apple Silicon)**: download `HamsterNut-macOS.zip` from the [releases page](https://github.com/echoapus/notepad/releases). The app is not notarized by Apple yet; see the [macOS guide](apps/macos/README.md) for opening it the first time.
- **iOS/iPadOS 17+**: sign and install it with Xcode on a Mac; see the [iOS guide](apps/ios/README.md).
- **Windows 10/11**: Release 0.1.1-Beta contains the macOS app only. CI builds the Windows app on each manually started run and keeps the NSIS installer in **Actions → Build** for 14 days. The Windows app has not been fully tested on real hardware. See the [Windows guide](apps/windows/README.md).

## Developer documentation

The platform guides above explain how to build from source. The design documents are in Traditional Chinese: [architecture](docs/ARCHITECTURE.md), [FFI contract](docs/FFI.md), [requirements and status](docs/RFP.md) and [development rules](docs/WORKPLAN.md).

## License

[GNU GPL version 3 or later](LICENSE) (`GPL-3.0-or-later`). Third-party components keep their own licenses.
