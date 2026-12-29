# HamsterNut (iOS and iPadOS)

HamsterNut runs on iOS and iPadOS 17 or later. Notes live in the app’s `Documents/Notes` folder, accessible in Files under **On My iPhone** or **On My iPad**. WebDAV sync runs while the app is in the foreground. The interface and built-in labels are in English, including **Unfiled**.

The Default theme uses hazel brown in light mode and hamster orange in dark mode. Rename and Move swipe actions use the app accent. The 17 pt editor uses a body line height of about 1.8 times the font size, and Markdown preview defaults to 17 px with a 1.85 line height.

In **Settings → Appearance**, set **Preview Font** (System, Serif, Monospace), **Preview Font Size**, and **Preview Width** (Narrow, Medium, Wide, Full) independently of the editor. Medium retains the existing reading column on iPad. Preview preferences persist and apply to HTML and PDF exports.

**Settings → Editor** offers Auto-Pair Brackets and Quotes and Continue Lists on Return (both on by default), plus Typewriter Mode (off by default), which keeps the caret line near the vertical centre while editing.
Paste URLs as Links (on by default) links selected single-line text. Paste Web Content as offers Markdown (default) or Plain Text. Web images retain their original URLs.

In the editor, paste or drop an image, or use **More Actions → Insert Image…** or **Choose Photo…**. **Images** settings offer **Resize Large Images** (Off, 1600 px, or 2400 px by default), **Convert HEIC, TIFF and BMP to JPEG or PNG** (on by default), and **Image File Names** (Random by default, Date and Time, or Note Title). Large supported still images shrink without enlargement. When conversion is enabled, still HEIC, HEIF, TIFF, and BMP images are converted to upright JPEG at quality 0.85 (or PNG when transparent) with metadata removed, even if they are within the size limit or **Resize Large Images** is **Off**; when off, only images larger than the limit are resized. PNG transparency is preserved, resized photos use upright JPEG at quality 0.85 with metadata removed, and GIF, SVG, WebP, animated images, multi-page TIFF files, and images that cannot be resized keep their original data. Names are sanitized and duplicate names receive numeric suffixes. Images move with a trashed note and sync normally.

The text editor keeps accepting typing and formatting during sync. It saves the draft after sync and merges clean disk changes; conflicts keep the local draft for resolution. Deferred drafts are stored in Application Support when the app backgrounds or a note screen closes, then recovered on launch if sync outlasts the background task.

**New Note** immediately opens `Untitled Note` in the chosen notebook with the title selected. Edit the title above the body. Leaving the field submits the rename. Press Return to submit and move to the start of the body once the rename finishes. Reloading the note, resolving a conflict, or successfully renaming the note clears any pending title. The title supports Dynamic Type and is omitted in the editor and preview when it matches the first Markdown heading.

Use the list’s title menu to switch between **All Notes**, a notebook, and **Unfiled** or to manage notebooks. Pinned notes appear first, followed by newest modified notes. Each row shows a date and a one-line excerpt, and VoiceOver also reads the notebook name. The **Search** field below the title searches titles and bodies across all notebooks. Results appear in relevance order, and the previous results stay visible while the new search runs. Press Search on the keyboard to dismiss it or use **Clear Search** to return to the selected list. Swipe right to pin or unpin, or left to delete, rename, or move a note.

The floating **New Note** button, shown as a pencil in a square, creates a note in the selected notebook or in **Unfiled**. **More** opens **Calendar**, the **Kanban** filter, and **Settings**. Pull down to refresh. The list footer appears when sync needs attention and opens Settings, where the current sync status is always available.

In a note, use the eye or pencil to switch between preview and editing. The title stays available to VoiceOver and Back history. The **More Actions** ellipsis opens note actions including **Pin** and **Unpin**. In the editor, **Show Note Properties** reveals the Markdown front matter and **Hide Note Properties** protects it from ordinary editing. Saves, merges, and recovery drafts use the complete text. Editing and preview share 24 pt side margins and 16 pt of space at the top. On wide iPad layouts, the text column is centered and capped at 680 pt. The borderless keyboard bar starts with Bold, Italic, Heading 1–3, Todo List (`- [ ]`), Bulleted List, Numbered List, and Link. All its buttons have at least a 44 × 44 pt target.

## Build on an Apple Silicon Mac

Install Xcode 15.3 or later, the matching iOS SDK and simulator runtime, Rust via rustup, and XcodeGen (`brew install xcodegen`). The project uses Swift 5 language mode (`SWIFT_VERSION: "5.0"`). Run these commands from the repository root.

```sh
./apps/macos/scripts/build-core.sh
cd apps/ios && xcodegen
open Notepad.xcodeproj
```

The shared script installs any missing Rust targets, generates the Swift bindings, and builds an ARM64 XCFramework for macOS, iOS devices, and the iOS Simulator.

Select an Apple Silicon simulator in Xcode to run the app.

GitHub Actions can produce an unsigned iOS IPA; it must be signed before it can be installed.

## Install on an iPhone or iPad

1. On the Mac, sign in with a free Apple ID in **Xcode → Settings → Accounts**.
2. In **Signing & Capabilities**, enable **Automatically manage signing** and select your **Personal Team** for `Notepad`. Personal Team signing requires a unique bundle identifier. If `com.local.notepad.ios` is taken, set a unique `PRODUCT_BUNDLE_IDENTIFIER` for the app in `project.yml`. Repeat the team selection after each XcodeGen run.
3. Connect and pair the device with the Mac. On the device, open **Settings → Privacy & Security → Developer Mode** and follow the prompts to restart and confirm. [Apple’s Developer Mode guide](https://developer.apple.com/documentation/xcode/enabling-developer-mode-on-a-device)
4. Run the `Notepad` scheme on the device. Personal Team provisioning profiles expire after 7 days. Rebuild and reinstall from Xcode when they expire. [Apple’s developer account guide](https://developer.apple.com/help/account/basics/about-your-developer-account)

App Store and TestFlight distribution require Apple Developer Program membership (US$99 per year). [Apple Developer Program](https://developer.apple.com/programs/)

## Notebooks

HamsterNut groups notes into notebooks. New notes are created at the root of `Documents/Notes`. Notes in subfolders stay in place and appear under **Unfiled** until you assign a notebook.

### Manual verification

1. Use the floating **New Note** button from **All Notes**, a notebook, and **Unfiled**. Check that each immediately opens `Untitled Note` in the correct notebook or **Unfiled**, with the keyboard open and the title selected. Enter a title, press Return, and check that typing continues at the start of the body. Change the title again and tap the body to verify that leaving the field saves it. Reopen an existing note and check that it does not focus automatically.
2. Choose **New Notebook…** from the title menu, select the new notebook, and choose **Rename…** from the same menu. Check that a blank name disables **Save**. Enter the name of another notebook with different capitalization and check that saving shows an error.
3. Use the note menu or swipe action to choose **Move to Notebook…**. Check that the note appears in the destination. On iPad, move an open note and immediately type in it. Check that saving succeeds without a conflict.
4. Select a notebook containing notes and choose **Delete…** from the title menu. Check that the confirmation shows the note count and that confirming moves those notes to Trash and returns the list to **All Notes**.
5. Sync with a Mac. Rename a notebook on one device while moving a note on the other. Check that both devices agree and that no conflict copy appears.
6. Select a notebook and search for text from another notebook. Check that a title match appears ahead of a newer, pinned body match. Edit the query and check that results stay visible until the new results arrive. Submit the query to dismiss the keyboard, then clear it and check that the same notebook filter returns. Check pinned-first order, date and excerpt text, the **More → Kanban** filter, and Back navigation on iPhone. On iPad, check the sidebar toggle and switch notes while editing to verify that the draft is saved or recoverable. With Full Keyboard Access and VoiceOver, verify the menus, search field and clear button, note rows, and **New Note** button. Check that the button leaves room to scroll the last row fully into view.

## Kanban, Calendar, links, and export

- Notes with `kanban: true` open as boards with warm column and card colors. Use **Edit as Text** to switch to Markdown. Touch and hold a card to edit, move, or delete it. Moving a card into the last column marks it complete, and moving it out reopens it.
- **Calendar** opens a Monday-first month grid. Distinct shapes and accessibility hints mark a daily note and local note activity. Select a date to open or create its daily note, and see notes created or modified on that date.
- Type `[[` while editing to replace the row above the keyboard with matching note titles, then tap one to insert the link.
- With note properties hidden, select all, type or paste, and undo. Toggle **Show Note Properties** to verify that the front matter survives. Add a first Markdown heading that matches the note title and verify that it is shown only once in the editor and preview.
- In Preview, follow `[[wiki links]]`. While editing or previewing, open **More Actions → Linked from** to see notes that link to the current note. The menu appears when there are backlinks.
- Choose **Export HTML** or **Export PDF** from **More Actions** to share the saved note. A progress indicator takes the place of the ellipsis while the file is prepared.
