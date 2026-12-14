# Notepad for Windows

Phase 1 covers notebooks, multiple editor tabs, Markdown formatting and preview, light and dark themes, and trash. The app creates its vault at `%USERPROFILE%\Documents\Notepad` on first launch. It uses the repository's Rust core and stores notes as UTF-8 Markdown.

Phase 2 implements WebDAV and local folder sync. The phase 2 Windows app has yet to be built. Kanban, Todo, and Calendar are planned for phase 3. Trash supports restoring notes and permanently emptying the entire trash. Single-note permanent deletion requires a core API that is currently unavailable.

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

Open the repository's **Actions → Build** workflow and select a successful run with a **Windows app and installer** job. Download the setup executable under **Artifacts** and run it. Artifacts are retained for 14 days. The workflow runs only when manually dispatched.

## Manual checklist

- Launch with an empty vault. Create notebooks and notes. Confirm Unfiled appears first and try each sort order and the filter.
- Rename and move an open note, then type as soon as the editor becomes writable. Confirm no disk conflict appears. If a conflict prevents a move, resolve it and retry the same destination. Drag a note onto another notebook. Rename, merge, and delete notebooks. Confirm the deletion prompt reflects the affected notes and deleting an open note closes its tab.
- Open several notes, drag to reorder their tabs, close a tab, and restart. Confirm tab order, selection, and per-tab preview mode are restored. Use the arrow keys on a tab to switch and Alt+Arrow to reorder.
- Type Markdown with emoji and CJK text. Check wrapping, caret/selection alignment while scrolling, highlighting, and the word count. Try the format toolbar and Ctrl+B, Ctrl+I, Ctrl+Shift+X, Ctrl+Shift+E, and Ctrl+K. Check Enter on ordered lists and tasks and Tab and Shift+Tab in a fenced code block.
- Verify autosave updates **Saved** and persists edits when switching tabs or closing the app. Change an open file externally with a clean editor and confirm the editor reloads. Repeat with unsaved edits and try both **Keep mine** and **Use disk version**. Delete a dirty note externally and try **Keep mine** to recover the draft as a new note, then repeat with **Discard draft** to close the tab.
- Use Ctrl+P to enter preview, click inside the preview, and use Ctrl+P again to return to the editor. Confirm fenced code, Mermaid, and an inserted local image render. Verify the editor and preview follow both theme family and appearance, and switching appearance leaves the family labels unchanged. Verify a Markdown image referencing a path outside the vault cannot load.
- Open a vault containing trash items older and newer than 30 days. Confirm startup removes only the expired items. Restore an item and confirm it returns to the sidebar. Empty Trash and reopen the app. Confirm the items are gone. Try keyboard-only navigation and check visible focus and control labels.

### Phase 2 sync checklist

- In **Sync Settings**, select **WebDAV**, enter a server URL, username, and password, then use **Test Connection** and **Save**. Try an invalid URL, wrong credentials, and a disconnected server. Check **Offline** or the error text, then reconnect and verify **Synced** and the last sync time.
- Restart the app and save the same WebDAV account with a blank password to verify that Windows Credential Manager supplies it. Inspect the WebView preferences and the vault for passwords. Use **Sign Out** to verify the saved credential is removed, sync is off, and local notes remain.
- Select **Local Folder** and enter a full path outside the vault. Verify the app rejects a relative path and the core reports an overlapping folder. Exercise **Sync Now** in the toolbar and Ctrl+Shift+S in the editor and preview.
- Close Sync Settings without saving edits to the WebDAV URL and username or the local folder path. Reopen it and verify the fields show the saved values or are blank when no values are saved.
- Turn automatic sync on. Verify that an autosave and a note rename each trigger the core’s edit debounce and that the selected interval triggers periodic sync. Turn automatic sync off and verify that startup, **Sync Now**, and a normal window close still attempt sync with the configured target. Restart with a slow server and confirm the local sidebar appears while startup sync is still running.
- Close with unsaved edits and verify the edits reach the local vault before the final sync attempt. Repeat with a stalled server and verify the window closes within 10 seconds after saving, or sooner on a second close request. During an automatic sync, confirm the editor pauses autosave and reconciles open tabs afterward. With a dirty tab and a remote change, verify the draft is preserved and both disk-change actions remain available.
- Set the deletion ratio and minimum file count. Verify the warning shows the total and missing counts on each side. Trigger the warning during automatic sync while **Test Connection** is running and verify there are no further automatic runs while the warning is pending. Try **Cancel**, reopen from **Review Deletions**, and exercise **Restore Missing Files** and **Sync Deletions** on a disposable vault. Change the missing paths while the dialog is open and verify the core requests fresh confirmation when required.
- Sync conflicting edits and verify the status bar shows the conflict count. Open the `<title> (conflict YYYY-MM-DD)` copy and its original from the list and confirm they open in tabs.
