# HamsterNut for Windows and Linux

On Windows, the app creates its vault at `%USERPROFILE%\Documents\Notepad` on first launch. It uses the repository's Rust core and stores notes as UTF-8 Markdown.

The interface uses hazel brown in light mode and hamster orange in dark mode. The editor and its highlighting layer both default to 16 px with a 1.8 line height. Markdown preview defaults to 17 px with a 1.85 line height.

In Markdown preview, click a resolved wiki link such as `[[Note title]]` or a title under **Linked from** to open that note in a tab. Trash supports restoring notes, permanently deleting individual notes, and emptying Trash. **More actions → Export HTML** saves a standalone HTML file to `%USERPROFILE%\Downloads` and reveals it in File Explorer. Use **More actions → Print / Save as PDF** to print the Markdown preview.

Edit the title above the body. Enter commits and focuses the body. Leaving the field, including switching to Preview or Board with Ctrl+P, also commits the title. Escape or a blank title restores the current title. **Use disk version** discards the title draft along with the body draft. A new note opens with its title selected. The editor and preview omit the separate title when it matches the first Markdown heading. Use **More actions → Show Note Properties** to edit the raw front matter and **Hide Note Properties** to return to the body. Saves and merges use the complete Markdown.

The text editor keeps accepting typing and formatting during sync. Draft saves wait until sync ends, then merge clean disk changes; conflicts keep the draft for the disk-change actions.

**Quick Open** (`Ctrl+O`) searches note titles and opens a result in a tab, including when the editor or preview has focus. An empty search lists recently modified notes.

Type `[[` in the editor to list matching note titles at the bottom of the editor. Use the arrow keys, then Enter or Tab to insert, or Esc to close. **Linked from** also appears, collapsed, while editing.

Shortcuts work in the editor and the preview: `Ctrl+N` new note, `Ctrl+Shift+N` new Kanban board, `Ctrl+W` close tab, `Ctrl+Shift+T` reopen the last closed tab, `Ctrl+Tab` and `Ctrl+Shift+Tab` switch tabs, `Ctrl+\` toggle the sidebar, and `Ctrl+=`, `Ctrl+-`, `Ctrl+0` change the editor font size. **Settings** opens a single dialog. Its **Appearance** tab holds the theme, appearance, editor font size and independent **Preview Font** (System, Serif, Monospace), **Preview Font Size** (17 px by default) and **Preview Width** (Narrow, Medium, Wide, Full). Medium retains the 80ch reading width. The preview settings persist and apply to HTML export and Print / Save as PDF. Its **Editor** tab offers Auto-Pair Brackets and Quotes and Continue Lists on Return (both on by default), plus Typewriter Mode (off by default) to keep the caret line near the vertical centre. Paste URLs as Links (on by default) links selected single-line text, and Paste Web Content as offers Markdown (default) or Plain Text. Web images retain their original URLs. Its **Sync** tab holds sync preferences and status. The dialog remembers the selected tab for the session. Names and confirmations use in-app dialogs.

Use the editor’s **Insert → Image** file picker, paste an image, or drop image files into the editor. **Images** settings offer **Resize Large Images** (Off, 1600 px, or 2400 px by default) and **Image File Names** (Random by default, Date and Time, or Note Title). Large supported still images shrink without enlargement. PNG transparency is preserved, resized photos use upright JPEG at quality 0.85 with location metadata removed, and GIF, SVG, WebP, animated images, and images that cannot be resized keep their original data. Names are sanitized and duplicate names receive numeric suffixes. Only ULID-named images appear in **Clean Up Unused Images…** and can be trashed individually. Date and Time and Note Title images still move with a trashed note and sync normally.

The **Notes** sidebar groups notes under expandable notebooks sorted by title, with **Pinned** at the top when needed and **Unfiled** at the bottom. Notebook rows show counts, and note rows show an icon, title and short modification date. The header menu creates notebooks and boards, sorts notes by title, creation date or modification date, and opens the notes folder. Use a notebook’s context menu to create notes, rename, merge or delete it. Drag notes onto notebook rows or **Unfiled**, or use their move menus. Search finds titles and bodies across notebooks and displays matching snippets. Press `Ctrl+Shift+F` to focus search. The icon buttons directly below search open **Todo** and **Calendar** or toggle the **Kanban** tree filter. They show their names where space allows and offer tooltips. New notes and boards go to the selected notebook, or **Unfiled** when no notebook is selected. Notebook collapse states and **More** expansion persist across launches. **More** contains **Trash**, **Settings**, **Show Notes Folder**, and **Sync Now**.

The editor centers text in a column about 80 characters wide. The tab strip appears when at least two tabs are open, including Todo and Calendar. Select text to show the floating format bar at the top centre of the editor, then press Tab to reach the buttons. **More actions** also contains insertion and formatting commands, pinning, word count, and save status. Sync alerts appear for errors, offline status, conflicts, and pending deletions. When no note is open, use **New Note** in the empty editor.



## Build on Windows

Use Windows 10 or 11 with the Microsoft C++ Build Tools (Desktop development with C++), WebView2, and stable Rust with the MSVC toolchain. Run the following from `apps/windows` in PowerShell.

```powershell
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
cargo install tauri-cli --version "^2.13" --locked
cargo tauri dev
```

Run `cargo tauri build` to build the release UI and package an NSIS installer. Find the installer in `target\release\bundle\nsis`. The installer downloads the WebView2 bootstrapper when WebView2 is missing.

## Download the CI installer

Open the repository's **Actions → Build** workflow and select a successful run with a **Windows app and installer** job. Builds of the renamed revision package `HamsterNut_0.1.0_x64-setup.exe`. Download the setup executable under **Artifacts** and run it. Artifacts are retained for 14 days. The workflow runs only when manually dispatched.

## Linux (.deb)

Linux uses the same Tauri app and is untested. In the manually dispatched **Actions → Build** workflow, download the `hamsternut_*.deb` artifact from the **Linux app (.deb)** job. On a Debian-based distribution with WebKitGTK 4.1 available, install it with:

```sh
sudo apt install ./hamsternut_*.deb
```

The vault is created at `$HOME/Documents/Notepad`. **More → Show Notes Folder** opens it in the desktop file manager. HTML exports go to `$HOME/Downloads`. WebDAV requires an installed and unlocked Secret Service keyring such as GNOME Keyring or KWallet.

## Manual checklist

- Launch with an empty vault and check **Unfiled** is last. Create notebooks and notes, try each sort order, and check notebook counts, pinned duplicates, icons, short dates and search snippets. Collapse notebooks, **Pinned** and **Unfiled**, restart, and verify their states persist. Select a notebook and check that the pencil button and new-note and new-board shortcuts file items there. Repeat in **Unfiled**. With keyboard focus in the tree, use Up and Down, Left and Right, Enter and Shift+F10 (context menu). Check visible focus and screen-reader announcements of levels, counts, expansion and selection.
- Rename and move an open note using its context menu and drag and drop (including to **Unfiled**), then type as soon as the editor becomes writable. Confirm no disk conflict appears. Drop a note on its current notebook and verify it is unchanged. If a conflict prevents a move, resolve it and retry the same destination. Rename, merge, and delete notebooks. Confirm the deletion prompt reflects the affected notes, deleting an open note closes its tab, and removing the selected notebook clears the selection and new notes default to **Unfiled**.
- Open the Note Options menu with the keyboard, Tab through its enabled controls, and check that Esc returns focus to the menu button. Check focus and selected rows in forced-colors mode. Expand **More**, restart, and confirm it stays expanded.
- Open several notes, drag to reorder their tabs, close a tab, and restart. Confirm tab order, selection, and per-tab preview mode are restored. Use the arrow keys on a tab to switch and Alt+Arrow to reorder.
- Create a note and verify its title is selected. Rename with Enter and by tabbing away, then check that Escape restores the title. Add a matching first heading and verify that the editor and preview show the title once. With properties hidden, select all, paste, and undo. Reveal the properties to verify that the header survived, then repeat after an external header edit merges into the open note.
- Type Markdown with emoji and CJK text. Check wrapping, caret and highlight alignment while scrolling, and the word count in **More actions**. Select text with the mouse and keyboard, then use the floating formatting buttons and undo the edit. Check that typing, Escape, scrolling, focus leaving the editor, and IME composition dismiss the bar. Try Ctrl+B, Ctrl+I, Ctrl+Shift+X, Ctrl+Shift+E, and Ctrl+K. Check Enter on ordered lists and tasks and Tab and Shift+Tab in a fenced code block.
- Verify autosave updates **Saved** in **More actions** and persists edits when switching tabs or closing the app. Change an open file externally with a clean editor and confirm the editor reloads. Repeat with unsaved edits and try both **Keep mine** and **Use disk version**. Delete a dirty note externally and try **Keep mine** to recover the draft as a new note, then repeat with **Discard draft** to close the tab.
- Try every shortcut above with focus in the editor, in the preview, and after closing the last tab. Confirm they do nothing while a dialog is open or an IME is composing. Close a tab with unsaved edits and reopen it. Collapse the sidebar, change the font size, restart, and confirm both are remembered and the highlighted text still lines up with the caret.
- Rename a note, then submit an empty name and confirm the inline error. Confirm Esc cancels, Enter submits, focus returns to the previous control, and delete dialogs start on **Cancel**.
- Use Ctrl+P to enter preview, click inside the preview, and use Ctrl+P again to return to the editor. Confirm fenced code, Mermaid, and an inserted local image render. Verify the editor and preview follow both theme family and appearance, and switching appearance leaves the family labels unchanged. Verify a Markdown image referencing a path outside the vault cannot load.
- Open a vault containing trash items older and newer than 30 days. Confirm startup removes only the expired items. Restore one item and confirm it returns to the sidebar. Permanently delete one item and confirm the other items remain. Empty Trash and reopen the app. Confirm the items are gone. Try keyboard-only navigation and check visible focus and control labels.

### Sync checklist

- Open **Settings** and check that **Appearance** and **Sync** are the available tabs, in that order. Use Left and Right to switch tabs, Home and End to jump to the ends, and Tab to enter the selected panel. Check screen-reader names, selected state, and visible keyboard focus. Close and reopen Settings with **Sync** selected, then repeat with **Appearance** selected.
- In **Settings → Sync**, select **WebDAV**, enter a server URL, username, and password, then use **Test Connection** and **Save**. Try an invalid URL, wrong credentials, and a disconnected server. Check **Offline** or the error text, then reconnect and verify the warning clears. Check **Synced** and the last sync time in **Settings → Sync**.
- Restart the app and save the same WebDAV account with a blank password to verify that the system credential store supplies it (Windows Credential Manager or Secret Service). Inspect the WebView preferences and the vault for passwords. Use **Sign Out** to verify the saved credential is removed, sync is off, and local notes remain.
- Select **Local Folder** and enter a full path outside the vault. Verify the app rejects a relative path and the core reports an overlapping folder. Exercise **More → Sync Now** and Ctrl+Shift+S in the editor and preview.
- In **Settings → Sync**, edit the WebDAV URL and username or the local folder path without saving. Switch to **Appearance** and back to verify the draft remains. Close Settings, reopen it, and verify the saved values or blank fields are restored and the password field is empty.
- Turn automatic sync on. Verify that an autosave and a note rename each trigger the core’s edit debounce and that the selected interval triggers periodic sync. Turn automatic sync off and verify that startup, **Sync Now**, and a normal window close still attempt sync with the configured target. Restart with a slow server and confirm the local sidebar appears while startup sync is still running.
- Close with unsaved edits and verify the edits reach the local vault before the final sync attempt. Repeat with a stalled server and verify close waits for the active sync before saving the draft. During an automatic sync, type in the editor and confirm autosave waits until sync ends; clean changes merge into every open tab and conflicting drafts keep both disk-change actions.
- Set the deletion ratio and minimum file count. Verify the warning shows the total and missing counts on each side. Trigger the warning during automatic sync while **Test Connection** is running and verify there are no further automatic runs while the warning is pending. Try **Cancel**, reopen from **Review Deletions**, and exercise **Restore Missing Files** and **Sync Deletions** on a disposable vault. Change the missing paths while the dialog is open and verify the core requests fresh confirmation when required.
- Sync conflicting edits and verify the status bar shows the conflict count. Open the `<title> (conflict YYYY-MM-DD)` copy and its original from the list and confirm they open in tabs.

### Kanban, Todo, and Calendar checklist

- Use **New Kanban Board** in the sidebar and **File** menu. Verify the default columns and try supplying custom columns separated by commas or line breaks. Open a board from the sidebar and switch between **Edit Markdown** and **Board**. Restart and check the saved tab mode.
- Add, rename, move, and delete columns. Add, edit, check, and delete cards. Paste multiline text into a column or card prompt and verify line breaks become spaces. Drag a card into the highlighted gap immediately after the next card. Try the first and last gaps, and drop into an empty column. Verify continuation lines and completion state, try the keyboard movement controls, and open a vault note linked from a card. Change the board externally during a drag and confirm the incoming file is preserved.
- With **More** collapsed, enter a search and click **Kanban** below search. Confirm search clears and the tree only includes boards in the chosen sort order and hides notebooks without boards. Click **Kanban** again to restore the full tree. Open **Todo** and **Calendar** using the adjacent buttons, check their selected and disabled states, tooltips, keyboard focus and activation, and screen-reader names. Reorder their tabs, restart, and check their positions and the active tab. Check the shortcuts at a narrow window width and confirm **More** contains **Trash**, **Settings**, **Show Notes Folder**, and **Sync Now**.
- Open **Todo** in an empty vault with sync off and confirm it creates **Todo** in **Unfiled**. With a configured target waiting for its first successful sync, confirm automatic creation waits. After a failed sync, use **Add** to create the note and its first item. With multiple todo notes, rename and move the oldest one, then verify new items still go to it. Check incomplete items sort by due date with undated items after them, and completed items come last.
- Edit a todo inline and refresh the vault through an unrelated note change. Confirm the draft remains. Set and clear the todo’s due date, check and uncheck it, and verify past due dates are highlighted. Delete a todo with continuation lines and recover it using **Undo** and Ctrl+Z. Check that holding Ctrl+Z triggers at most one undo and that a focused date input keeps its own shortcut handling. Delete items from two different notes and externally edit the note from the most recent deletion. Verify the first undo attempt preserves the external edit and the next undo recovers the earlier deletion.
- In **Calendar**, check Monday headings, month navigation across a year boundary, and **Today**. Compare daily note, local creation and modification date, and open todo markers. Select a day, toggle a due todo, and open an activity note. Use **Create Daily Note** and **Open Daily Note** for the same day and verify there is one daily note in **Unfiled**.
- Start sync while a board or shortcut tab is open. Verify write controls pause and edits to displayed cards and todos become available again once the views have refreshed. With automatic sync on, perform a Kanban edit, a todo edit or undo, and a daily note creation separately. Verify each schedules sync through the five-second edit debounce.
