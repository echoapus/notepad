# HamsterNut (macOS)

HamsterNut is a native Markdown note-taking app for Apple Silicon (`arm64`) and macOS 14 or later. It uses SwiftUI and a Rust core connected through UniFFI.

The flat note list shows a one-line body excerpt for each note.

The Default theme uses hazel brown in light mode and hamster orange in dark mode. Your macOS system accent takes precedence. The editor defaults to 16 pt with the 1.6 line-spacing setting, and saved editor preferences take precedence. Markdown preview defaults to 17 px with a 1.85 line height.

The text editor keeps accepting typing and formatting during sync. It saves the draft after sync and merges clean disk changes; conflicting drafts stay in the editor.

## Download and install a CI build

1. Sign in to GitHub (artifacts require a signed-in account). Open a successful [Actions → Build](https://github.com/echoapus/notepad/actions/workflows/build.yml) run for the renamed revision and download `HamsterNut-macOS.zip` under **Artifacts**. Artifacts are kept for 14 days. To generate a fresh build, choose **Run workflow** or run `gh workflow run build.yml`.
2. Unzip the download once and move `HamsterNut.app` to Applications (`/Applications`). The Apple Silicon release build uses ad hoc signing and has yet to be notarized by Apple.
3. Clear the app’s quarantine attribute in Terminal, then open it from Finder. Choose a folder for your notes on first launch.

   ```sh
   xattr -dr com.apple.quarantine /Applications/HamsterNut.app
   ```

See the architecture guide for CI and command-line download compatibility. [Architecture guide, section 11](../../docs/ARCHITECTURE.md#11-開發與發佈)

## Prerequisites

1. **Xcode 15.3 or later**, including Command Line Tools. Check that `xcode-select -p` points inside `Xcode.app`. The project uses Swift 5 language mode (`SWIFT_VERSION: "5.0"`).
2. **Rust via rustup**. Install it from [rustup.rs](https://rustup.rs). The build script installs the `aarch64-apple-darwin` target if needed.
3. **XcodeGen**. Install it with `brew install xcodegen`.

## Build

From the repository root, run the following commands.

```bash
cd apps/macos

# Build the Apple Silicon Rust core, Swift bindings, and NotepadFFI.xcframework.
./scripts/build-core.sh

# Generate Notepad.xcodeproj from project.yml.
xcodegen generate

# Open in Xcode, then press ⌘R to build and run.
open Notepad.xcodeproj
```

> [!NOTE]
> - Local builds use ad hoc signing (`CODE_SIGN_IDENTITY = "-"`) with App Sandbox disabled (`ENABLE_APP_SANDBOX = NO`). You can run them without an Apple Developer account.
> - Run `./scripts/build-core.sh` after changing the Rust core or FFI interface. Run `xcodegen generate` after adding or removing Swift files.
> - `HamsterNut.app`, `build/`, `Notepad/Generated/`, `Frameworks/NotepadFFI.xcframework`, `Notepad/Info.plist`, and `Notepad.xcodeproj` are generated and ignored by Git.

## Features

- **Vault and notebooks.** Choose or change the notes folder. The **Notes** sidebar shows expandable notebooks by title, with a **Pinned** section for pinned notes and **Unfiled** at the bottom. Each notebook shows its note count, and notes show an icon, title and short modification date. The header menu creates notebooks, sorts notes by title, creation date or modification date, creates boards and opens the vault in Finder. Collapse states persist across launches. Click a notebook or note to select the notebook for **New Note** and **New Kanban Board**. Drag notes onto notebooks or **Unfiled**, or use **Move to Notebook…**. Notebook context menus provide creation, rename, merge and delete actions. Search finds titles and bodies across the vault and displays matching snippets. The previous results and snippets stay visible until the new search finishes. **No notes match** appears after the current search finishes with no results. Press `⌘⇧F` to focus search or `⌘\` to toggle the sidebar.
- **Shortcuts.** The icon buttons directly below search open **Todo** and **Calendar** or filter the list to **Kanban** boards. **Todo** is one standalone list per vault, stored in `.todos/todo.md` and kept apart from notes; items can have due dates. Existing notes marked `todo: true` stay ordinary notes. **Calendar** shows note activity and due todos and opens or creates daily notes marked `daily: YYYY-MM-DD`. The shortcuts show their names where space allows and offer tooltips.
- **More.** The disclosure remembers whether it is expanded and contains **Trash**, which opens the deleted notes list.
- **English interface.** The app is named **HamsterNut**, uncategorized notes appear under **Unfiled**. New Kanban boards default to **To Do**, **In Progress**, and **Done**. Migrating a legacy blank folder still uses the name `未命名` to preserve its notebook ID.
- **Tabs.** The tab bar appears when at least two tabs are open. Click to switch, close with `⌘W`, reopen with `⌘⇧T`, and drag to reorder. Each tab retains its editing or preview mode and scroll position. HamsterNut restores tabs on relaunch.
- **Quick Open.** Use **File → Quick Open…** (`⌘O`) to search note titles, see their notebooks, and open a result in a tab. With an empty search, recently modified notes appear first.
- **Markdown editing and highlighting.** The plain-text TextKit 2 editor highlights Markdown asynchronously with debouncing. It uses UTF-16 offsets and supports Chinese text, emoji, and IME composition. Adjust the font, text size (`⌘+` and `⌘-`), and centered line width. Autosave preserves the undo stack.
- **Format menu and shortcuts.** Apply bold (`⌘B`), italic (`⌘I`), strikethrough (`⌘⇧X`), inline code (`⌘⇧I`), headings 1–3 (`⌘1`–`⌘3`), body text (`⌘⌥0`), bulleted, numbered, or todo lists, and block quotes. Insert links (`⌘K`), images, tables, code blocks (`⌘⇧C`), and Mermaid templates.
- **Floating format bar.** Finish selecting text with the mouse, or pause briefly after selecting with the keyboard, to show common formatting controls beside the selection. Press `Esc` to dismiss the bar and keep the selection. Keyboard and VoiceOver users can access the same commands from **Format**.
- **Code blocks.** Rounded code boxes use `syntect` highlighting. Use the language label to search for and change the language. HamsterNut remembers the last language used. Use `Tab` and `⇧Tab` to change indentation, and press `Enter` to continue it. Pressing `Enter` after an opening fence inserts the closing fence.
- **Image import.** Choose a file under **More Actions → Insert → Image…**, paste an image or screenshot, or drag an image file into the editor. HamsterNut stores images under `assets/<noteULID>/<filename>.<ext>` and inserts a percent-encoded relative Markdown link. **Images** settings offer **Resize Large Images** (Off, 1600 px, or 2400 px by default) and **Image File Names** (Random by default, Date and Time, or Note Title). Large supported still images shrink without enlargement. PNG transparency is preserved, resized photos use upright JPEG at quality 0.85 with location metadata removed, and GIF, SVG, WebP, animated images, and images that cannot be resized keep their original data. Names are sanitized and duplicate names receive numeric suffixes. Only ULID-named images appear in **Clean Up Unused Images…** and can be trashed individually. Date and Time and Note Title images still move with a trashed note and sync normally.
- **Typing helpers.** **Settings → Editor** offers Auto-Pair Brackets and Quotes and Continue Lists on Return (both on by default), plus Typewriter Mode (off by default), which keeps the caret line near the vertical centre while editing.
- **Smart paste.** Editor settings offer Paste URLs as Links (on by default) to link selected single-line text, and Paste Web Content as (Markdown by default, or Plain Text). Web images retain their original URLs when converted to Markdown. If no text is available after conversion or plain-text fallback, a copied bitmap is imported as a local image.
- **Link completion.** Type `[[` in the editor to list matching note titles. Use the arrow keys, then Return or Tab to insert, or Esc to close. A collapsed **Linked from** row also appears below the editor when other notes link to this one.
- **Preview and export.** HamsterNut creates and closes its `WKWebView` as needed, loads local images through `vault://`, renders Mermaid, retains scroll position, and opens external links in the default browser. Click a resolved wiki link such as `[[Note title]]` or a title under **Linked from** to open that note in a tab. In **File**, choose **Export as HTML…** (`⌘⇧E`) to save a standalone HTML file or **Export as PDF…** to open the same print dialog as `⌘P`.
- **Editor header.** Use the top-right controls for **Outline**, editing and preview, and **More Actions**. The menu contains edit-mode inserts, rename, pinning, export, print, **Sync Now** when enabled, total and selected word counts, and the last saved time. The empty editor shows a hamster and a **New Note** button.
- **Title and note properties.** Rename a note in the title field above the body. Press Return to save the title and focus the body, or Escape to cancel. A new **Untitled Note** opens with its title selected. The editor and preview omit the separate title when the first Markdown heading matches. Use **More Actions → Show Note Properties** to edit the raw front matter, then **Hide Note Properties** to return to body-only editing. The editor hides and protects closed front matter by default.
- **Status bar, Trash, and sync conflicts.** The status bar appears for offline sync, errors, conflicts, or a pause for pending deletions. Open **Sync Conflicts** to review the original and the conflict copy. The sidebar tree marks conflict copies with `⚠`. Restore or permanently delete individual notes, or empty Trash. Items older than 30 days are removed on launch.
- **Settings (`⌘,`).** Choose a sync method (**Off**, **WebDAV**, or **Local Folder**). Test WebDAV connections, store passwords in Keychain, and sign out. Choose a theme, appearance, font, font size, and line width. Configure tab width, autosave delay, and default code block language. View or change the notes folder, remove unused images, or empty Trash.
- **Sync scheduling.** HamsterNut starts the scheduler when it opens a vault, syncs 5 seconds after saving edits, checks every 5 minutes and on returning to the foreground, then refreshes clean tabs and reconciles dirty tabs with disk. It stops the scheduler safely when switching vaults or quitting.

## Manual verification on a Mac

以下清單供平台手動驗收使用。

If a note changes on disk while you edit, conditional saving reports an error and keeps the editor text. Copy your edits before merging manually. A save failure also cancels any attempt to close the tab, switch vaults, or quit so your text stays in the editor. On earlier code, isolated checks verified background saves, conflict protection, and quit behavior. `tests/SaveSmoke.swift` covers successive saves, external changes, quit protection, and UTF-16 code box boundaries.

Prepare two local folders such as `~/Desktop/TestVaultA` and `~/Desktop/TestRemote`.

1. **Open and switch vaults**
   - On first launch, choose **Choose Notes Folder** and select an empty folder. Check that HamsterNut initializes it and opens the main window.
   - Check for the hamster, **Nothing stashed yet**, and **New Note**. Create a note, close its tab, and check for **No note open**.
   - Relaunch and check that HamsterNut restores the last vault and tabs.
   - In **Settings → Notes Folder → Change Location…**, switch to a different folder. Check that the notebook list, tabs, and sync status reset.
   - Open a copy of an older vault containing root notes, an empty folder, and nested folders with notes such as `Work/Meetings`. Check that root notes appear in **Unfiled**, that old folders become single-level notebooks named by their relative paths, and that note files stay in place while empty folders are removed. Reopen the vault and check that notebooks are created only once. Move a migrated note to **Unfiled**, reopen the vault, and check that it stays there.
2. **Create, rename, move, merge, delete, and restore**
   - Create a notebook from the sidebar menu and select it. Use the sidebar’s **New Note** button and the menu’s **New Kanban Board** action. Verify that both are filed there. Select **Unfiled** and create a note. Switch vaults and relaunch the app to check that a new note defaults to **Unfiled** until a notebook is selected.
   - Rename a note from **More Actions** immediately after typing and verify the draft is saved under the new title. Repeat from its sidebar context menu. With an unresolved disk conflict, verify that the draft stays in the editor. Rename a notebook from its context menu and verify that its row updates. Use **Move to Notebook…** and drag and drop to move a note to another notebook and then to **Unfiled**. Check that the note file path stays the same.
   - Open notebook A’s context menu and choose **Merge Into… → B**. Cancel once, then confirm. Verify that A disappears, B has all of the notes, and the selection clears and new notes default to **Unfiled**.
   - Choose **Delete Notebook…** for a notebook containing notes. Verify the confirmation count, cancel once, then confirm. Check that the selection clears and new notes default to **Unfiled** and that restoring a note from **More → Trash** places it in **Unfiled**. Remove an empty selected notebook externally and verify the same selection fallback.
   - Delete one note whose notebook still exists. Open **More → Trash** and check that the original notebook and deletion date appear. Choose **Restore** and verify that the note returns to its notebook. Move two notes to Trash, permanently delete one, and verify the other remains. Use **Delete All Permanently** to empty Trash.
3. **Editing, highlighting, and tabs**
   - Resize the window with a long paragraph, both with and without **Limit Line Width**. Check that text wraps to the available width and the right edge remains visible. Switch to a short note and check that the editor fills the visible height.
   - Scroll to the middle of a long note, switch to a short note, then switch back. Check that the old scroll position returns after layout.
   - Open one tab and check that the tab bar is hidden. Open at least three tabs, drag their labels to reorder them, and open a sidebar note from the list. Check that reordering, opening, and switching work.
   - Enter mixed Chinese and English text, emoji, front matter, headings, bold and italic text, strikethrough, inline code, quotes, lists, tables, and links. Check that highlighting lines up with the text.
   - Show and hide note properties. With properties hidden, use Select All, Backspace, paste, Undo, and Redo. Check that the body changes and the saved front matter stays intact. Try composing text with an input method and dragging in plain text in separate attempts on an empty note whose closing delimiter has no trailing newline. Check that the body starts on the next line.
   - After an inline rename fails, focus the title and press Return to retry without retyping it. Check that entering the saved title again clears the failed draft. A successful rename from **More Actions** or the sidebar, or a reload after sync, should also clear the draft and show the saved title.
   - Compose text with a Traditional Chinese input method such as Zhuyin or Cangjie. Check that composition continues smoothly and underlines clear when it ends.
   - Pause typing for autosave, select text, and open **More Actions**. Check the last saved time, total word count, and selected word count. Switch tabs, close one with `⌘W`, and reopen it with `⌘⇧T`. Check that state and scroll position are preserved.
4. **Format menu and shortcuts**
   - Drag to select text, then try selecting with Shift and the arrow keys. Check that the bar appears after mouse-up or a brief keyboard pause, moves below selections near the top of the editor, and follows the selection after applying bold or a heading. Press `⌘Z` to undo the formatting.
   - With text selected, press `Esc` and check that the selection remains. Select again and check that typing, scrolling, opening Find, changing tabs or modes, and switching windows dismiss the bar. With an IME, check that the format bar stays hidden during composition.
   - Enable **Full Keyboard Access** in System Settings. Use `Tab` to focus note rows and tabs, then press Space to open notes and switch tabs. Use the keyboard to open **More Actions** and activate the header buttons. Check that VoiceOver reads their names.
   - Try `⌘B`, `⌘I`, `⌘⇧X`, `⌘⇧I`, `⌘1`–`⌘3`, `⌘⌥0`, `⌘K`, and `⌘⇧C`. Check that repeating a shortcut toggles the format off.
   - Try the list, todo, and quote commands in **Format**. Press `Enter` to continue a marker and press it again on an empty marked line to clear it.
   - Insert custom tables and Mermaid templates from both **Format** and **More Actions → Insert**. Use **Code Block…** to choose a language. Check undo with `⌘Z`.
5. **Code blocks**
   - Type ```` ```rust ```` and press `Enter`. Check that HamsterNut inserts a closing fence and leaves the cursor between the fences.
   - Type code and check the rounded box and highlighting. Use `Tab` and `⇧Tab` to indent without leaving the editor, and `Enter` to continue the previous line’s indentation.
   - Click the language label at the top right of the box. Search for and select a language such as `swift`, or choose **Plain Text (No Language)**. Check that only the opening fence changes and highlighting refreshes.
6. **Image import**
   - Choose a file with **Format → Insert Image…** or **More Actions → Insert → Image…**. Check that both commands are disabled while syncing. Paste a screenshot or copied image, and drag an image from Finder to a specific point in the editor.
   - Set **Paste Web Content as** to **Plain Text**, then use **Copy Image** in a browser and paste a bitmap with HTML and no plain text. Check that the image is imported. Check that HTML with neither plain text nor image data leaves the editor text intact. Switch to Markdown and check that copied web content with an image URL produces a Markdown image link.
   - Check that the image is stored under `assets/<noteULID>/<filename>.<ext>` and that the editor inserts a working relative Markdown image link for each naming option.
   - With **Image File Names** set to Random, insert an image and remove its reference, then choose **Settings → Notes Folder → Clean Up Unused Images…**. Check that the image appears and can be moved to Trash.
7. **Preview, Mermaid, and printing**
   - Choose **Switch to Preview** in the editor header or press `⌘⇧P`. Check headings, tables, code boxes with language labels and **Copy** buttons, and local `vault://` images. Click an external `https://` link and check that it opens in the default browser.
   - Check that a ```` ```mermaid ```` block renders a flowchart using the bundled Mermaid library.
   - Press `⌘P` in preview and editing modes. In the system print dialog or PDF preview, check that **Copy** buttons are hidden and long lines of code wrap.
   - Return to editing with `⌘⇧P` and check that editing and the scroll position are restored.
8. **Settings (`⌘,`)**
   - In **Appearance**, switch among Default, Solarized, and Nord themes and Light, Dark, and System appearances. Check that the editor and preview update together. Change the editor font and size and toggle **Limit Line Width**. Set **Preview Font** (System, Serif, Monospace), **Preview Font Size** (17 px by default), and **Preview Width** (Narrow, Medium, Wide, Full) independently. Confirm that Medium retains the 80ch reading width, and that the preview, HTML export, and print/PDF use the chosen settings. Relaunch to check persistence. On upgrade, the old preview size is preserved using the previous editor size.
   - In **Editor**, change the tab width, autosave delay, and default code block language and verify each in the editor or a code block.
   - In **Notes Folder**, check the path, changing folders, cleaning up unused images, and emptying Trash.
9. **Local Folder and WebDAV sync**
   - Choose **Local Folder** as the sync method, select `TestRemote`, and save. Choose **More Actions → Sync Now** and check that the files appear in the remote folder and that the status bar stays hidden during normal sync and appears only when attention is needed.
   - In a second vault, or by editing the remote folder directly and triggering sync, edit different paragraphs to verify downloads and three-way merge. Check that the edits merge on both sides and that the notebook list and any unmodified open tabs refresh automatically.
   - With a WebDAV server, enter its URL, username, and password, choose **Test Connection**, save, and sync. Relaunch to check that the password is read from Keychain. Choose **Sign Out** and check that sync stops and the Keychain password is removed.
   - Disconnect the network or enter an unreachable URL. Check that the status shows **Offline** or **Sync failed** and that the app remains open.
10. **Sync conflicts**
    - Edit the **same passage** in two vaults, or in a local vault and `TestRemote`, then sync.
    - Check that the new conflict copy is named `<title> (conflict YYYY-MM-DD)`, that the sidebar marks it with `⚠`, and that the status bar shows **⚠ 1 conflict**. Check that a legacy copy named `<title> (衝突 YYYY-MM-DD)` is also recognized.
    - Click the conflict indicator, then choose **Open** for the original and the copy. Check that both open in tabs.
    - Copy any edits you want to keep into the original note, then delete the conflict copy. Check that the sidebar updates and the conflict indicator disappears. If the conflict popover is open when sync clears the last conflict, check that it displays the empty state.
11. **Sidebar tree and shortcuts**
    - Try each **Sort By** option. Check notebook title order, note order within each notebook, **Pinned** duplicates, note counts, icons and short modification dates. Check that **Unfiled** stays last. Collapse notebooks, **Pinned** and **Unfiled**, then relaunch to verify their states persist. Check that newly created notebooks start expanded.
    - From a notebook, search for a word in a different notebook and verify that a snippet appears. Clear search to return to the tree. Try Up and Down to navigate, Left and Right to collapse, expand or move between parent and child, and Tab and Space with Full Keyboard Access. With VoiceOver, check notebook counts, expanded and collapsed states and selection. Drag an open note to a notebook and then to **Unfiled**, and verify that its tab and saved text survive. Drop it on its current notebook and verify there is no change.
    - With **More** collapsed, use the shortcut buttons below search to open **Todo** and **Calendar** repeatedly and check that each uses one tab. Search for a note, click **Kanban**, and verify that search clears and only boards and their notebooks appear. Click **Kanban** again to restore the full tree. Resize the sidebar, check tooltips and selected states, and use Tab and Space with Full Keyboard Access. Check that VoiceOver announces **Shortcuts** and the button names. Expand **More** and check that it contains **Trash** and that its disclosure state persists after relaunch.
12. **Todo**
    - In a vault without `.todos/todo.md`, open **Todo**. Check that the list is empty, no note is created, and adding the first item creates `.todos/todo.md`. Check that the file does not appear in the sidebar, search, Quick Open or Trash, and that existing `todo: true` notes stay ordinary notes.
    - Add items with and without due dates, including overdue items and several due on the same day. Check that open items sort by due date, undated open items follow, and completed items appear at the bottom. Overdue dates should have a warning color. Check marking items complete and incomplete, **Hide Completed**, editing in place, and setting and clearing due dates.
    - Add an indented description beneath a todo, delete the item from **Todo**, and press `⌘Z`. Check that undo restores the item, its position, and the description. Edit `.todos/todo.md` in an external editor and check that **Todo** reloads. Insert a row before the target item in an external editor, then edit the target and check that adjacent items stay intact.
    - Open **Todo** while sync downloads an existing list. Check that it loads that list after sync. Change the same item on two Macs, sync both, and check that the other version appears as a **Standalone Todo (conflict YYYY-MM-DD)** note in **Sync Conflicts**. Open the due date popover before starting sync, then check that **Set** and **Clear** are disabled and `⌘Z` leaves todo files untouched during sync. Delete an item, then switch or close tabs and check that `⌘Z` leaves that deletion in place.
    - While editing an item, delete a preceding item or move the original item externally. Check that the text field stays with the correct item. Paste multiline text when creating and editing todos and check that line breaks become spaces. Try to save text ending in ` 📅 2026-12-20` and check for an input error and preservation of the draft.
13. **Calendar and daily notes**
    - Check that weeks start on Monday, today is outlined, and **Previous Month**, **Next Month**, and **Today** work. Create a note with a `created` timestamp whose offset crosses midnight. Check that the note appears under the date in the Mac’s local time zone. Check that daily notes, created or modified notes, and open todos due that day display accent-colored, gray, and orange dots, respectively.
    - Select a date and choose **Create Daily Note**. Check that the date-titled Markdown note opens in **Unfiled** and has `daily: YYYY-MM-DD` in its front matter. Return to the same date and open the original note. If more than one daily note exists for that date, check that Calendar opens the earliest one.
    - Mark a due todo complete in **Calendar** and check that **Todo** updates. The orange dot should disappear when all todos due that day are complete. Check that a note created and modified on the same day appears only once. Click the note title beside **Created** or **Modified** to open it.
    - Set **Open Notes in** to **Preview**. Check that opening an existing note from Calendar opens it in Preview if it had no open tab, and that creating a daily note opens the editor.

## Report build or runtime errors

When reporting a problem on a Mac, include the following.

1. The failing stage, such as `build-core.sh`, `xcodegen generate`, compilation or linking in Xcode, or a runtime crash.
2. The complete error. For terminal commands, include the full output with the last 30–50 lines. For Xcode build failures, collect a log with the following command and include every relevant `error:` section with filenames and line numbers.

   ```bash
   xcodebuild -project Notepad.xcodeproj -scheme Notepad -configuration Debug build 2>&1 | tee build.log
   ```

3. The macOS version and the output of `xcodebuild -version`, `swift --version`, `rustc --version`, and `xcodegen --version`.
