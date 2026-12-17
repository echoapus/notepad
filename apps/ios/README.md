# HamsterNut (iOS and iPadOS)

HamsterNut runs on iOS and iPadOS 17 or later. Notes live in the app’s `Documents/Notes` folder, accessible in Files under **On My iPhone** or **On My iPad**. WebDAV sync runs while the app is in the foreground. The interface and built-in labels are in English, including **Unfiled** and **Todo**.

The Default theme uses hazel brown in light mode and hamster orange in dark mode. Rename and Move swipe actions use the app accent. The 17 pt editor uses a body line height of about 1.8 times the font size, and Markdown preview defaults to 17 px with a 1.85 line height. These appearance changes have yet to be built or tested.

The text editor keeps accepting typing and formatting during sync. It saves the draft after sync and merges clean disk changes; conflicts keep the local draft for resolution. Deferred drafts are stored in Application Support when the app backgrounds or a note screen closes, then recovered on launch if sync outlasts the background task. This change has not yet been built or tested.

**New Note** immediately creates `Untitled Note` in the chosen notebook, opens it, and places the caret at the end of the body with the keyboard open. Existing notes retain their current opening behavior. Use **More Actions → Rename…** while viewing a note to change its title. This change has not yet been built or tested.

Search the Notes list by title and body across notebooks; results show each notebook and a snippet, and clearing the search restores collapsed groups. Body search has not been built or tested yet. **All Notes** shows every note, newest modified first, with its notebook and relative modified date when available. Both lists keep note actions open while results update. These additions have not yet been built or tested.

The shared core now provides a one-line body excerpt in each note summary for future list subtitles. This change has yet to be built or tested.

## Build on an Apple Silicon Mac

Install Xcode 15.3 or later, the matching iOS SDK and simulator runtime, Rust via rustup, and XcodeGen (`brew install xcodegen`). The project uses Swift 5 language mode (`SWIFT_VERSION: "5.0"`). Run these commands from the repository root.

```sh
./apps/macos/scripts/build-core.sh
cd apps/ios && xcodegen
open Notepad.xcodeproj
```

The shared script installs any missing Rust targets, generates the Swift bindings, and builds an ARM64 XCFramework for macOS, iOS devices, and the iOS Simulator.

Select an Apple Silicon simulator in Xcode to run the app. CI run 49248074666 built `Notepad` with its embedded `NotepadWidget` extension and compiled `NotepadTests` for the simulator. Simulator tests have yet to run.

## Install on an iPhone or iPad

1. On the Mac, sign in with a free Apple ID in **Xcode → Settings → Accounts**.
2. In **Signing & Capabilities**, enable **Automatically manage signing** and select the same **Personal Team** for both `Notepad` and `NotepadWidget`. Personal Team signing requires unique bundle identifiers. If `com.local.notepad.ios` is taken, set a unique `PRODUCT_BUNDLE_IDENTIFIER` for the app in `project.yml` and use `<app-bundle-id>.widget` for the widget. Repeat the team selection after each XcodeGen run.
3. Under **App Groups** on both targets, verify that `group.com.local.notepad.ios` is selected. Add the capability if it is missing and select the same group on both targets. App Group IDs are registered to one team. If the ID is taken, register a unique group and update both entitlements files and `groupID` in `Shared/TodoWidgetStore.swift`. If Xcode cannot provision App Groups for your Personal Team, use a team that can provision the group for real-device verification. [Apple’s App Groups guide](https://developer.apple.com/documentation/xcode/configuring-app-groups) · [Apple’s team registration guidance](https://developer.apple.com/forums/thread/831282)
4. Connect and pair the device with the Mac. On the device, open **Settings → Privacy & Security → Developer Mode** and follow the prompts to restart and confirm. [Apple’s Developer Mode guide](https://developer.apple.com/documentation/xcode/enabling-developer-mode-on-a-device)
5. Run the `Notepad` scheme on the device. Personal Team provisioning profiles expire after 7 days. Rebuild and reinstall from Xcode when they expire. [Apple’s developer account guide](https://developer.apple.com/help/account/basics/about-your-developer-account)

App Store and TestFlight distribution require Apple Developer Program membership (US$99 per year). [Apple Developer Program](https://developer.apple.com/programs/)

## Notebooks (M7)

HamsterNut groups notes into notebooks. New notes are created at the root of `Documents/Notes`. When each device first opens a vault in the updated app, it migrates the old folders and leaves the note files in place.

### Manual verification

1. Use **Add** (+), a notebook’s **New Note** action, and **Unfiled → New Note**. Check that each immediately opens `Untitled Note` in the correct group with the keyboard open and caret after the front matter. Reopen an existing note and check that it does not focus automatically. Rename the new note through **More Actions → Rename…**. Check that notebooks are sorted by name and expand and collapse individually. Notes without a notebook appear in **Unfiled** at the end.
2. Touch and hold a notebook to rename it. Check that a blank name disables **Save**. Enter the name of another notebook with different capitalization and check that saving shows an error.
3. Touch and hold a note and choose **Move to Notebook…**, or swipe and choose **Move**. Check that the note appears in the destination. On iPad, move an open note and immediately type in it. Check that saving succeeds without a conflict.
4. Delete a notebook containing notes. Check that the confirmation shows the note count and that confirming moves all its notes to Trash.
5. Sync with a Mac. Rename a notebook on one device while moving a note on the other. Check that both devices agree and that no conflict copy appears.
6. Collapse a notebook, search for a title in another notebook and for `Untitled Note`, then clear the search. Check that the same notebook remains collapsed. Open, rename, move, and delete a search result. Open **All Notes** and check newest-first order, notebook names, relative dates, row actions, and Back navigation after opening a note.

## Todo screen and widget (M9)

The English interface, Todo screen, and interactive WidgetKit widget passed CI compilation. Device verification is pending.

**Todo** shows items from all Markdown notes with `todo: true`. Use `- [ ] text 📅 YYYY-MM-DD` to enter an item with a due date in Markdown. The widget reads open items from an App Group snapshot and queues completions there. The widget uses only the shared App Group files. HamsterNut applies pending changes to the vault on launch or return to the foreground, before starting sync. Tapping the widget outside a checkbox opens **Todo**.

### Manual verification

1. With sync off and no todo notes, open **Todo** from the top of **Notes**. Check that it opens on iPhone and iPad and creates a `Todo` note under **Unfiled**. With sync enabled on a fresh vault, open **Todo** while the first sync is running. Check that it waits and uses a downloaded list if one exists.
2. Add items to multiple notes with `todo: true`. Check that the screen shows all lists, includes source titles when there are multiple lists, and adds new items to the oldest list. Complete and reopen an item, edit its text, set and clear its due date, and toggle **Hide Completed**.
3. Swipe left to delete an item and tap **Undo**. Check that its original Markdown is restored. Repeat the deletion, change that note in Files, then tap **Undo** and check that an error appears, the stale undo entry is removed, and the changed file is preserved. Repeat and edit, complete, or add a todo in the same note. Check that these changes clear its earlier undo entry. Delete an item and tap **Dismiss** to hide the bar while keeping the deletion.
4. Add the **Todo** widget to the Home Screen in all three sizes. Add open items due yesterday, today, on a later date, and with no due date. Check that the widget orders them by due date with undated items last, shows English date labels and only open items, and shows **No todos** when empty. Verify that editing a todo in Markdown and receiving one from sync both update the widget.
5. With HamsterNut in the background, tap a widget checkbox. Check that the row disappears and the app stays in the background. In Files, check that the Markdown has not changed yet. Tap the widget title or text to open **Todo**. Check that the item is now complete in the vault and the completion syncs to another device.
6. Queue a completion with the app in the background, then insert a different Markdown item above it in Files. On returning to HamsterNut, check that the uniquely matching item completes. Repeat with two matching texts away from the original index and verify that neither is completed. Try several widget checkboxes in quick succession and verify that all queued changes apply.
7. To verify retry behavior, use a disposable vault and make the note unwritable or change it between the app’s read and conditional save. Confirm that the app leaves the change pending, restore write access, and reactivate the app to verify that it retries.
8. With the widget configured, save a non-todo note and check that the App Group’s `todo.json` keeps its modification time. Remove the snapshot file and refresh Notes. Check that the app recreates it even if there are no open todos.

## Kanban, Calendar, links, and export

The existing features passed CI compilation and await device verification. The Calendar additions below have not yet been built or tested.

- Notes with `kanban: true` open as boards. Use **Edit as Text** to switch to Markdown. Touch and hold a card to edit, move, or delete it. Moving a card into the last column marks it complete, and moving it out reopens it.
- **Calendar** opens a Monday-first month grid. Distinct shapes and accessibility hints mark a daily note, local note activity, and open todos due that day. Select a date to open or create its daily note, view open and completed todos due that day, toggle and undo their completion, open their source notes, and see notes created or modified on that date.
- Type `[[` while editing to replace the row above the keyboard with matching note titles, then tap one to insert the link. This change has not been built or tested yet.
- In Preview, follow `[[wiki links]]`. While editing or previewing, open **More Actions → Linked from** to see notes that link to the current note. The menu appears when there are backlinks.
- Open **Export** in the note toolbar to share the saved note as an HTML or PDF file.
