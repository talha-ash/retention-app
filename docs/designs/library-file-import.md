# Library file import and export

*   **Author:** Talha
*   **Status:** Draft
*   **Date:** 2026-12-02

--------------------------------------------------------------------------------

## Overview

The person who already creates, renames, saves, and deletes decks can bring card files into the open library and write that library back out. A note is the stored record. A card is one side the popup shows. Import opens a file chooser for one or more `.apkg`, `.csv`, `.txt`, and `.tsv` files. A spreadsheet that does not already name its separator, note type, deck, and columns asks for those options before anything is saved. A file that already names them can confirm in one step. A package adds its notes under the deck names inside the package. It does not replace the library, and it does not copy Anki's review history.

Cards that have never been shown share one library cap for the whole library. That cap is how many popup starts fit in the library's own hours at the gap the popup already waits. The cap counts opens, not distinct cards. A tighter window or a longer gap lowers the next local day's cap. A missed local day does not raise it. On a day that also has reviews, new cards still appear: the popup alternates a new card and a review inside that one stream of shows. Cards that already have a popup time keep it. Export stays the notes text file the app already writes, and the Notes page shows where that file went. Popup times stay out of the file.

Stored text is markdown. `html: true` strips tags before storage. The popup draws the stored markdown with the headings, paragraphs, lists, bold, and italics it already has.

## The Problem

The library screen can create a deck, rename it, save its hours, and delete it. It cannot take a card file from the place the user keeps files. The only import path is a folder the app calls an inbox. The user must copy a `.txt`, `.tsv`, or `.apkg` into that folder, open a page labeled Notes, and press Add. A `.csv` in that folder is ignored. An empty inbox shows no import action, only export. The user looking at Save and Delete never sees a control labeled Import.

That hidden path also treats every new note as due immediately. A note with no stored popup time is eligible at once, and the popup keeps scanning those notes. A large package or spreadsheet therefore opens the corner card for every new note, as fast as the gap allows, including notes the user has never studied and notes whose Anki dates this app does not use.

The export that exists writes the notes to a fixed file and then clears the status line, so the user is not shown the path. A later import of that file has to keep matching the same notes. A second copy, or a move into another deck, would split one card into two schedules.

A single library cap is required because the corner popup is one interruption at a time, inside a window of hours. Anki's default of 20 new cards per deck does not fit a 9:00–18:00 window with 45 minutes between popups, and a package with many decks would multiply that number. The cap is one number for the library, equal to the starts that fit. Reviews are not postponed until a later day, and new cards are not postponed until the reviews are finished. They share the shows the window can hold.

A deck whose own hours never overlap that library window cannot show its new cards. The import result has to say so. Leaving it unsaid would look like a failed import.

## Goals

*   From the open library, the user can choose one or more `.apkg`, `.csv`, `.txt`, and `.tsv` files without copying them into an inbox first.
*   A spreadsheet that does not already name its separator, note type, deck, and columns is not written until the user has seen a preview and confirmed it. Cancel writes nothing.
*   Deck names inside a package, a deck header, or a deck column are kept. A new spreadsheet note goes to the deck the user chose. An existing note stays in its current deck and keeps its popup time.
*   One confirmed batch is saved once, or not at all. A failure on a later file does not leave the earlier files applied.
*   Never-shown cards share one library cap per local day, equal to the popup starts that fit in the library window at the gap the popup actually waits. The cap counts opens, not distinct cards. A missed local day does not add unused places. The count survives a restart. A dismissed never-shown card stays never-shown and can open again after a restart when the count still has room. Inside one running process, the gap since the previous popup stops an immediate repeat. The Notes page shows `{count} of {ceiling} new cards shown today` and how many never-shown cards are still waiting.
*   On a day that also has reviews, new cards still appear, alternating with those reviews inside the same stream. The window does not grow a second set of shows.
*   After import or export, the Notes page names what happened: per file, added, updated, and skipped, with the reason, and the path of an export.
*   A file this app exported can be imported again and updates the same notes.

## Non-Goals

*   Replacing the open library from an Anki collection package.
*   Creating note types, tags, parent decks, a media folder, or an HTML renderer. A name containing `::` stays one deck.
*   Copying Anki intervals, ease, queues, or review history into this scheduler.
*   Anki's review-per-day limit, or a new way to reschedule a card the user has already answered.
*   Changing the corner popup's appearance, or adding an Allow HTML control.
*   Exporting `.csv`, `.tsv`, or `.apkg` in addition to the current notes text file.
*   Renaming notes or cards in the UI, the docs, or the types. A note is the stored record. A card is one side the popup shows.
*   Importing or deleting files that are already sitting in the inbox when the app starts.
*   A separate import log beyond the result on the Notes page.

## Open Questions

*   None for the goals. The file chooser is the desktop file portal, chosen by the author. The daily count and the import order are specified in the technical plan.

## Risks & Mitigations

Cancel writes nothing. If the desktop portal is not running, Import shows that reason on the Notes page and does not read the inbox. A file that fails to parse, a row the plan refuses, or a publish that fails before either rename leaves `collection.anki21` and `decks.json` as they were. The publish moves the old note collection aside, puts the new one in place, then puts the new deck list in place. If the deck rename fails, the old note collection is moved back. A crash between those two renames can leave the new notes beside the old deck list. A grade saved while the dialog is open stays in `memory.sqlite`, which this publish does not touch. A missing or unreadable `new_today.json` does not stop the library from loading. The Notes page shows "New-card count could not be read," and the count is treated as 0 until the next opened new card rewrites the file. Files already in the inbox stay on disk. Startup does not read or delete them. The 32 MiB, 64 MiB, and 20,000-note checks in the implementation plan are memory guards. They are not this daily cap.

--------------------------------------------------------------------------------

## Technical Plan (Architecture)

Import and the daily cap are two separate paths. Import reads files and publishes notes and deck names. The popup decides which never-shown card may open today. Import does not write popup times, and the popup does not read the files.

`shown.json` is the per-deck next-allowed list. `memory.sqlite` is popup memory. `root.json` is the library hours and gap. `pause.json` is the pause mark. The root id and the library id are the same id: `roots/<root_id>` and `exports/<root_id>.txt`.

```mermaid
flowchart TD
  notesPage[Notes page of the open library]
  portal[Desktop file portal]
  read[Read every selected file]
  options[Options only when a spreadsheet is missing separator, note type, deck, or columns]
  preview[One preview for every selected file]
  publish[Publish notes and deck list together]
  popup[One-second popup tick]
  ceiling[Library cap and shown-today count]
  show[Open one corner card]

  notesPage --> portal
  portal --> read
  read --> options
  options --> preview
  read --> preview
  preview --> publish
  popup --> ceiling
  ceiling --> show
```

### File chooser

The Notes page of the open library offers Import. That button asks the desktop file portal, `xdg-desktop-portal`, for one or more files. The filter is `.apkg`, `.csv`, `.txt`, and `.tsv`. The call is asynchronous. The one-second popup tick keeps running while the dialog is open. A dismiss returns to the Notes page, writes nothing, and shows no error. A portal error is a status line and does not fall back to the inbox.

There is no dialog crate in the app today. The portal client is a new dependency. The layer-shell window does not draw the file dialog itself. If the portal is not running, Import fails with that reason on the Notes page. It does not fall back to the inbox.

The inbox list and the sentence that tells the user to drop a file there are removed. Files already in the inbox stay on disk. Startup does not read them.

Export stays the current notes text file. The Notes page shows the path that was written. The file still has no popup times.

### One batch, then one publish

Every selected file is read before any library file is replaced. A package and a spreadsheet do not share one form.

A note is the stored record. A card is one side the popup shows. The four note types are Basic (Front, Back), Reversed (Front, Back; two cards), Cloze (Text; one card), and Choice (Prompt, Choices, Correct, Explain; one card; Explain is stored and is not drawn). "Note type" and "body variant" are that enum. The first field is Front, Text, or Prompt.

A package is summarized as notes added under the deck names stored in the package. It does not ask for a separator, a note type, a destination deck, or a column map. A package note with no deck is skipped. A package is merged by `apply_notes` in `src/merge.rs`. It is not copied over `collection.anki21`. Anki due dates, intervals, and the review log are not read. A file whose name is `collection.apkg` is still a deck package here. It does not replace the library.

A spreadsheet is UTF-8 text. Quoted fields may contain the separator and line breaks. The same reader serves preview and the later save. `#` lines are file headers and prefill the form. Row 1 is a note until the user marks it as column names. "Already names its columns" means a `#columns` header, not a data row whose cells are `Front` and `Back`. When the file already names the separator, the note type, the deck, and the columns, those values fill the form and the user can confirm in one step. Otherwise the Notes page shows the options: separator, one of the four note types, destination deck, which column is which field, and what to do with a duplicate. The preview shows the face the popup will draw. The user can override the separator, the note type, the deck, and the mapping. Automatic detection fills only an empty separator, and only as tab or comma. The control can still select semicolon. Semicolon is a legal separator only as a form value, passed beside the file. `#separator` in a file is still only tab or comma.

Legal fields are Front, Back, Text, Prompt, Choices, Correct, Explain, and the guid column. Tags is unused. A required field left unmapped, or two columns mapped to one field, refuses that file. A missing note type is a prompt until confirm, not a failed parse.

There is no HTML control. A file marked `html: true` is stored by the strip the reader already performs: breaks become newlines, character codes become characters, and tags are removed. Package fields go through that same strip while the import plan is built. The popup then draws the stored markdown with the headings, paragraphs, lists, bold, and italics it already has.

Every selected file, package included, appears in one preview. A package does not get the options form. Confirm on that preview is the only write. Cancel on that preview writes nothing for the whole selection. `plan_import` takes the paths and, for each spreadsheet, the separator, note type, destination deck, column map, whether row 1 is column names, and the duplicate rule. It is called again when the form changes. Notes accepted from an earlier file in the selection are visible to the next file before the single publish. A new deck name that is empty or contains a newline or a tab is refused.

The write replaces `collection.anki21` and `decks.json` together, or it replaces neither. Write both temps in the library directory. Rename `collection.anki21` to `collection.anki21.bak`. Rename the note temp to `collection.anki21`. Rename `decks.json` to `decks.json.bak`. Rename the deck temp to `decks.json`. If the deck rename fails, rename `collection.anki21.bak` back over `collection.anki21`. If both renames succeed, delete both backups. Both files are then the new pair. An existing deck keeps its hours. A new deck is stored as inherit, so it uses the library hours. A name containing `::` is one deck name. The write does not modify `memory.sqlite`, `root.json`, the per-deck gap file, the pause file, or `new_today.json`. A grade saved while the dialog is open remains in `memory.sqlite`.

Three memory guards, separate from the daily cap: the sum of the selected file lengths over 32 MiB is refused before parse; one package is refused before decode when its collection entry is over 64 MiB; after the merge, a library that would hold more than 20,000 notes is refused. Nothing is written in any of those cases. Media inside a package is not read.

### Which note is which

The feature-range word "id" means the note guid. `notes.id` is the sqlite row number assigned in guid order and is not the match key. A parsed row has `guid: Option<Guid>`. Matching happens after the parse. `accept_text` does not call `stable_guid` and does not build a `Note`.

A non-empty guid that is already in the library updates that note's text. The stored guid, the deck, the popup time, and the import sequence stay. The destination deck on the form does not move it. A package deck does not move it either. Changing the note type of that note is refused. The preview names the note and both types, and confirm stays off until that row is left out.

If the guid is absent, the first field is the match. That field is Front, Text, or Prompt for the selected note type. The form opens on Update, matched within the selected note type. The user can narrow that match to the note type and the destination deck, skip matches, or add a new note. Update reuses the matched note's guid, deck, and `seq`. When the first field matches nothing, Update adds the row in the chosen deck. Skip writes nothing for a match and adds a non-match. Add as new always allocates a new guid. An empty first field matches nothing and is skipped. If a non-empty guid and the first field point at different notes, the preview names both, the batch is refused, and confirm stays off until that row is left out.

The same guid twice in one batch: the second row sees the first row's result. Two empty guids with the same first field: the second row sees the note the first row added or updated.

A new spreadsheet note uses the deck chosen on the form. A new package note uses the package deck name. The preview says "new in {name}" or "stays in {name}", and it names the hours that new deck will use.

`apply_notes` builds a `Note` only for a row that is added or updated. On add, `seq` is one past the highest `seq` already in the library and in this batch, and the guid is 16 lowercase hex bytes from the process randomness source, checked so it is unused in the library and in the batch, and it is not `stable_guid(deck, front)`. Stored notes use `seq >= 1`. A later update keeps the number. The note file is rewritten sorted by guid. The stored sequence is what keeps that sort from renumbering notes. The notes text export does not include `seq`. A rewrite by a build that does not store `seq` removes it, after which order is `notes.id` order.

### The daily cap

The popup tick runs once a second. It no longer treats a missing memory row as due at the start of unix time.

The cap is recomputed from the library's current hours and from the gap the popup actually waits. That gap is `gap_seconds` when the library has one, otherwise the gap in minutes times 60. The window includes its start and excludes its end. Convert the window to seconds before counting: `start_sec = start_minute * 60`, `end_sec = end_minute * 60`. Popup instants are `start_sec + k * gap` for `k >= 0` with `start_sec <= t < end_sec`. For 9:00–18:00 and a 45-minute gap that is `32400 + k * 2700 < 64800`, which is 12. A gap longer than the window still fits the one show at the opening. A gap of zero, or a gap that produces no instant, admits no never-shown card. A deck's own hours do not change this number. They only decide whether that deck's new card may be taken while those hours are closed. The shown-today integer is a different number. It is how many never-shown cards have been opened this local day.

The shown-today record is `data_dir/roots/<root_id>/new_today.json`, next to the per-deck gap file. It stores the local day and the count. It does not store whose turn is next or the time of the last popup. The gap file stays a list of deck names and next-allowed times. Import does not create or edit the shown-today file. A missing or unreadable file does not stop the library from loading. The Notes page shows "New-card count could not be read," and the count is treated as 0 until the next opened new card rewrites the file. The local day is the civil date of `unix + offset` using the tick's offset, with 1970-01-01 as day zero. A future day, a count that is not a non-negative integer, and an unparseable file are treated as missing. The next local day stores that day with count 0. It does not add unused places from the missed day. The count increases only when a never-shown card is actually opened.

The Notes page shows `{count} of {ceiling} new cards shown today` and `waiting`, where `waiting` is the number of never-shown cards whose deck hours overlap the library window. "Can show today" on the import result is the smaller of `ceiling - count`, the starts still left today, and `waiting`. Do not draw the tally on the library screen and the Notes page.

A never-shown card has no memory row and no pause time. The tick walks those cards in `seq` order, across decks. A deck whose hours are closed is skipped. The next card in an open deck can take the place. If that deck's hours never overlap the library window, the import result says those new cards will not show.

Both sides of a reversed note are offered on the same day only when both sides are still never-shown and two places remain in the cap and in the window. A reversed pair is `ord` 0, then a review when one is eligible, then `ord` 1. Both new-card starts must satisfy `now <= t < end`. If no review is eligible, the two sides are consecutive new cards and both starts must still fall in the window. A pair that fails that check is skipped, and the walk continues. Each side counts when it is shown. A side that already has a popup time is a review. Its never-shown mate counts as one card. A remaining start is a grid point `t` with `now <= t < end`.

Reviewed cards keep their popup time and their deck's gap. The window is one stream. It does not add a second set of shows. When a reviewed card and a never-shown card are both waiting, the tick alternates: a new card, then a review, then a new card, while the count is under the cap, the library window is open, and the gap since the previous popup in this process has passed. The first popup of a process has no last popup, so that wait is not applied, and the first popup may be a new card when the window opens. If only one place remains and both are waiting, the new card takes it. Reviews that do not fit stay due. New cards that do not fit stay never-shown and stay first in line the next local day. The cap counts opens. A dismissed never-shown card stays never-shown and can open again after a restart when the count still has room. Inside one running process, the gap since the previous popup stops an immediate repeat.

The result of a batch stays on the Notes page until the next library action. It names each file, with added, updated, and skipped, the reason, the logical record when a record is the problem, the decks created, and how many new cards can show today. A parse failure, a refused row, a memory-guard refusal, or a publish that fails before either rename leaves the library unchanged.

### What changes

*   `Cargo.toml` gains the portal client.
*   `src/main.rs` and `src/editor.rs` replace the inbox list with Import, the options and preview screens, the batch result, the shown-today line, and the export path.
*   `src/library.rs` stops listing the inbox and gains one batch entry that takes full paths and the spreadsheet form.
*   `src/format.rs` gains quoted-field parsing. A parsed row may have no guid. The existing HTML strip stays, and foreign package fields use it while the plan is built.
*   `src/merge.rs` applies the guid match, the first-field match, and add-as-new without moving an existing note's deck.
*   `src/disk.rs` publishes the note collection and the deck list through a backup rename, keeps `seq` across the guid sort, reads this app's collection without the package reader, and does not touch popup memory on import.
*   `src/review.rs` and `src/session.rs` admit never-shown cards under the cap and alternate them with reviews. `review.rs` reads and writes `new_today.json`.
*   `shown.json` stays the per-deck next-allowed list.

--------------------------------------------------------------------------------

## Alternatives Considered

### Leave import on the inbox and only start listing `.csv`

*   **Pros**: The inbox already calls the text reader and the package reader. No file dialog is required.
*   **Cons**: The user still has to copy a file into a hidden folder. An empty folder looks like import does not exist.
*   **Reason for Rejection**: Rejected by author: the user still has to copy a file into a hidden folder. An empty folder looks like import does not exist.

### Open the file dialog with a Rust dialog crate, or with zenity or kdialog

*   **Pros**: A crate or an external program can return paths without talking to the desktop portal.
*   **Cons**: A GTK dialog fights this layer-shell window. An external program is missing on some machines, and its failure looks like a broken Import button.
*   **Reason for Rejection**: Rejected by author: a GTK dialog fights this layer-shell window. An external program is missing on some machines, and its failure looks like a broken Import button.

### Name a deck after the file when the file names none

*   **Pros**: A spreadsheet with no deck column still lands somewhere without a question.
*   **Cons**: The same rows imported under a new file name become a second deck and a second set of notes. The user never chose that deck.
*   **Reason for Rejection**: Rejected by author: the same rows imported under a new file name become a second deck and a second set of notes. The user never chose that deck.

### Reject a spreadsheet that does not already name a note type

*   **Pros**: The current reader can keep failing the file when the note type header is missing.
*   **Cons**: A normal two-column sheet never imports. That is the file the user asked for.
*   **Reason for Rejection**: Rejected by author: a normal two-column sheet never imports. That is the file the user asked for.

### Treat every never-shown card as due now

*   **Pros**: No new daily count, and no change to the picker. A missing memory row is already treated as due immediately.
*   **Cons**: A large import opens the corner card for every new note, as fast as the gap allows.
*   **Reason for Rejection**: Rejected by author: a large import opens the corner card for every new note, as fast as the gap allows.

### Keep Anki's 20 new cards per deck

*   **Pros**: It matches Anki's default, including a separate budget per deck.
*   **Cons**: The default window, 9:00–18:00 with a 45-minute gap, fits 12 shows. Ten decks would mean ten separate budgets and a burst of popups.
*   **Reason for Rejection**: Rejected by author: the default window, 9:00–18:00 with a 45-minute gap, fits 12 shows. Ten decks would mean ten separate budgets and a burst of popups.

### Stamp the next batch of new cards with future popup times at import

*   **Pros**: The cap would survive a restart without a separate count, because those cards would look scheduled.
*   **Cons**: A card with a popup time leaves the cap. A missed day would then show the whole pre-assigned backlog. Import would also write popup memory, which the batch is not allowed to touch.
*   **Reason for Rejection**: Rejected during review: a card with a popup time leaves the cap. A missed day would then show the whole pre-assigned backlog. Import would also write popup memory, which the batch is not allowed to touch.

### Store the daily count in the import write, or in the per-deck gap file

*   **Pros**: One less file. The gap file already survives a restart.
*   **Cons**: Import would rewrite a file that also stores the next-allowed time. A failed parse of that file already fails the library load. A grade rewrites the whole gap file and would wipe an extra field.
*   **Reason for Rejection**: Rejected during review: import would rewrite a file that also stores the next-allowed time. A failed parse of that file already fails the library load. A grade rewrites the whole gap file and would wipe an extra field.

### Hold new cards until every due review has been shown

*   **Pros**: Reviews keep the window. The cap cannot push a due review to tomorrow.
*   **Cons**: A day full of reviews introduces no new cards, and the unused places do not carry forward. The imported cards look stuck.
*   **Reason for Rejection**: Rejected by author: a day full of reviews introduces no new cards, and the unused places do not carry forward.

### Hash "add as new" from the deck and the first field

*   **Pros**: The same rows import again as the same note, with no extra id.
*   **Cons**: That hash is the note that already exists. Add as new cannot create a second note, and a later import updates the original.
*   **Reason for Rejection**: Rejected during review: that hash is the note that already exists. Add as new cannot create a second note, and a later import updates the original.

### Let a matching id move to the deck chosen on the form

*   **Pros**: The destination deck on the form would describe every row, new or old.
*   **Cons**: The note's popup time is keyed by its guid and stays behind, while the deck's hours and pause state are keyed by the deck name. The card would study under new hours and leave its pause on the old deck.
*   **Reason for Rejection**: Rejected during review: the note's popup time is keyed by its guid and stays behind, while the deck's hours and pause state are keyed by the deck name. The card would study under new hours and leave its pause on the old deck.

### Build a second parser, an HTML renderer, or a separate import log

*   **Pros**: A spreadsheet module could guess columns. An HTML renderer would match Anki's Allow HTML checkbox. A log file would survive after the status line clears.
*   **Cons**: The text reader already understands Anki headers. The popup already draws headings, paragraphs, lists, bold, and italics. The Notes page can keep the result until the next library action.
*   **Reason for Rejection**: Rejected by author for HTML: no HTML control, and the existing tag strip stays. Rejected during review for the parser and the log: the text reader already understands Anki headers. The popup already draws headings, paragraphs, lists, bold, and italics. The Notes page can keep the result until the next library action.

### Replace the library from an Anki collection package

*   **Pros**: That is what Anki does for `collection.apkg` and a collection package. One file restores a whole collection.
*   **Cons**: It deletes the open library, including popup times that live in other files and would then point at notes that no longer exist.
*   **Reason for Rejection**: Rejected by author: replacing the library deletes notes whose popup times live in other files.

--------------------------------------------------------------------------------

## Detailed Implementation Plan

Do the work in four phases. Each phase must pass `cargo test` before the next starts. Phase 1: quote-aware reader, the parsed-row type, and `seq` on `Note`, with the Notes page still on the old import. Phase 2: `plan_import`, `commit_import`, and the backup rename. Phase 3: the daily cap and alternation in `review.rs`. Phase 4: the portal and the Notes-page screens. Phase 3 does not add `src/new_today.rs`.

Do not add a second text parser, an HTML renderer, a tags store, or a parent-deck split. Do not change `src/markdown.rs`, `src/memory.rs`, the FSRS call, the memory table columns, the schema of `shown.json`, `decks.json`, `root.json`, or `pause.json`. Do not store the daily count in any of those files.

### Target Files to Create/Modify

#### 1. `Cargo.toml` and `Cargo.lock` (Modify)

*   **Type / Scope**: Package manifest.
*   **Proposed Changes**: Add `ashpd` with the `async-io` feature and the `file_chooser` feature that release needs to expose the open-file call. The app's UI runs on smol through iced. Do not enable ashpd's tokio feature and do not start a second async runtime. The version is the release `cargo add` resolves that compiles against the iced 0.14 already in this `Cargo.toml`, with tokio disabled. Record that version in `Cargo.lock`. Do not write a version number into this design before that compile. No other crate is added by hand. `file_chooser` brings `serde_repr`.

#### 2. `src/model.rs` (Modify)

*   **Type / Scope**: Note value.
*   **Proposed Changes**: Add `seq: u64` to `Note`. Stored notes use `seq >= 1`. A parsed import row is not a `Note`. `study_cards` stays as it is: a reversed note is two cards. Do not add tags, HTML flags, or popup times to `Note`.

#### 3. `src/format.rs` (Modify)

*   **Type / Scope**: Text and package readers.
*   **Proposed Changes**: Replace the data-row split in `split_document` and `split_row` with one quote-aware scan. A quoted field may contain the separator and newlines. A quote inside a quoted field is two quotes. Header lines stay the `#` lines before the first record. Keep decoding `\n` and `\\` on unquoted cells so the current export still loads. A quoted import must not be required for that export.
    *   A parsed row has `guid: Option<Guid>`. Leave a missing guid as `None`. Do not call `stable_guid` from `accept_text`. Do not build a `Note` in `accept_text`. Keep `stable_guid` only so existing notes that were minted that way still round-trip.
    *   `#separator` in a file still wins and is still only tab or comma. When it is absent, the guess used to prefill the form is tab if the first record contains a tab, otherwise comma. Semicolon is a form argument, not a `#separator` token.
    *   Unknown note types still increment `skipped` and continue. A missing note type is a prompt until the user confirms the form. After confirm, a missing note type, a bad choice row, a non-UTF-8 file, and an unclosed quote fail the file. A logical record starts at 1 for the first record after `#` headers. A quoted newline does not increment it. `MissingNoteType`, `BadChoices`, and `UnclosedQuote` carry that record number and no guid when the guid is absent. A non-UTF-8 file names the file and no record.
    *   `html: true` keeps `html_text`. Package fields pass through that strip only while building the import plan for a foreign package. `html: false` and a missing html header leave the text unchanged. Loading the open library does not strip again.
    *   A package note with no resolved deck returns the existing skip. Do not use the deck-id-1 fallback for a new package import. The package SELECT stays `id, guid, mid, flds`.
    *   `scheduling_rows` stays a count and is still not applied.
    *   Own export bytes from `render_text` must still parse: tab separator, `#html:false`, guid column, escaped newlines, unquoted fields.

#### 4. `src/merge.rs` (Modify)

*   **Type / Scope**: Apply one parsed file to an in-memory library.
*   **Proposed Changes**: `apply_notes` stops copying the incoming deck onto a guid that already exists. A guid that already exists updates the body only when the note type is the same. A different note type is a refusal, not a write. First-field match runs only when the incoming guid is absent. The field is Front, Text, or Prompt. The default scope is the note type alone. The user can narrow it to that note type in the destination deck. Update reuses the matched note's guid, deck, and `seq`. When the first field matches nothing, Update adds the row in the chosen deck. Skip writes nothing for a match and adds a non-match. Add as new always allocates a new guid. On add, `seq` is one past the highest `seq` in the library and in the batch so far, and the guid is 16 lowercase hex bytes from the process randomness source, unused in the library and in the batch, and not `stable_guid(deck, front)`. An empty first field matches nothing and is skipped. If a non-empty guid and the first field point at different notes, the apply returns a refuse, the status names both notes, and the caller writes nothing. The same guid twice in one batch: the second row sees the first row's result. Two empty guids with the same first field: the second row sees the note the first row added or updated. Ignore a `reset` column. Do not read or write the in-memory due map.

#### 5. `src/disk.rs` (Modify)

*   **Type / Scope**: Note collection and deck list.
*   **Proposed Changes**: `notes_sqlite` still assigns `notes.id` in guid order. It also writes `seq` on each note and does not change `seq` while sorting. Add `load_library_notes`. It opens this app's `collection.anki21` directly, selects `seq` when the column exists, and does not call `accept_apkg`. When the column is missing, assign `seq` from the current `notes.id` order once and return those notes. A guid update keeps its sequence. Export `load_library_notes` from `src/lib.rs`.
    *   Replace the per-file `commit` used by import with one function that takes the already-merged notes and the next deck list. Write both temps in the library directory. Rename `collection.anki21` to `collection.anki21.bak`. Rename the note temp to `collection.anki21`. Rename `decks.json` to `decks.json.bak`. Rename the deck temp to `decks.json`. If the deck rename fails, rename `collection.anki21.bak` back over `collection.anki21`. If both renames succeed, delete both backups. Do not call `ensure_memory` from this function. Do not write `root.json`, `shown.json`, `pause.json`, or `new_today.json`.
    *   New deck names append as `inherit`. Existing deck rows keep their delivery, including an override. Deck names are not split on `::`. A new deck name that is empty or contains a newline or a tab is refused.
    *   `render_text` stays guid-sorted, `#separator:Tab`, `#html:false`, with the guid column and no sequence, no popup time, and no daily count. Escape the separator and newlines the way it does now.
    *   `load_library_notes` must return every stored note. The package skip rule does not run on that path.

#### 6. `src/library.rs` (Modify)

*   **Type / Scope**: Catalog actions for the open library.
*   **Proposed Changes**: Remove `inbox` and `import_inbox`. Add `plan_import` and `commit_import`. `plan_import` takes the paths and, for each spreadsheet, the separator, note type, destination deck, column map, whether row 1 is column names, and the duplicate rule. It reads every path, refuses the batch before parse when the sum of file lengths exceeds 32 MiB, and refuses one package before decode when its collection entry exceeds 64 MiB. Measure the first entry that exists among `collection.anki21b`, `collection.anki21`, and `collection.anki2`. For `collection.anki21` and `collection.anki2`, compare the zip uncompressed size and do not read the bytes when it is over 64 MiB. For `collection.anki21b`, compare the zstd frame content size when the frame header has one. When that size is missing or unknown, refuse the package and do not decode it. After the merge, refuse when the open library would hold more than 20,000 notes. Those checks are memory guards. They are not the daily cap. The errors are "The selected files are larger than 32 MiB," "The package collection is larger than 64 MiB," and "The library would have more than 20,000 notes."
    *   `plan_import` returns, per file and per logical record, add, update, skip, or refuse, with the deck that will be kept or assigned, the sequence that will be kept or appended, and the hours the new deck will use. It writes nothing. It is called again when the form changes. Rows already accepted are visible to the next row and the next file.
    *   `commit_import` publishes that plan through the new disk function and re-reads `decks.json`. It does not reload study state. The caller does that once. Only the preview confirm calls `commit_import`.
    *   `export_notes` stays `data_dir/exports/{open root id}.txt` and returns the path. The caller shows that path.

#### 7. `src/editor.rs` (Modify)

*   **Type / Scope**: Notes-page state.
*   **Proposed Changes**: Replace the inbox import message with the portal result, the options form, and the one preview. Hold the uncommitted plan. Success does not clear the status. The status stays until the next library action and lists, per file, added, updated, skipped, and refused, plus decks created and how many new cards can show today. That number is the smaller of `ceiling - count`, the starts still left today, and `waiting`. A failure names the file, the logical record when there is one, and the reason. It does not collapse those into "That did not work." Confirm stays off while any row is refused or any file failed to parse. Cancel drops the plan and writes nothing. Export status includes the returned path.

#### 8. `src/main.rs` (Modify)

*   **Type / Scope**: Notes page and portal task.
*   **Proposed Changes**: Remove the inbox copy and the per-file Add buttons. Import starts an iced `Task` that calls the portal open-file chooser with multiple selection and suffix filters `.apkg`, `.csv`, `.txt`, and `.tsv`, and no window identifier. Map each returned file URI with that version's path conversion. Do not parent the dialog to the layer-shell surface. A dismiss returns to the Notes page, writes nothing, and shows no error. A portal error is a status line and does not open the inbox.
    *   The options screen is drawn by this app, not by the portal. It offers separator, the four note types, a flat list of full deck names plus a new name, column mapping, and the duplicate rule. `Spanish::Verbs` is one row. The preview shows the parsed cells and the face `markdown::blocks` and `markdown::marks` will draw. Choice shows each option and which are correct, and says Explain is stored and is not drawn. Cloze shows one face. An unmapped column, including Tags, is listed as unused. The user can mark row 1 as column names. Until they do, row 1 is a note. A package is in the same preview and does not get this form.
    *   The Notes page shows `{count} of {ceiling} new cards shown today` and `waiting`. When a deck's hours never overlap the library window, the import result names that deck and says its new cards will not show. When `new_today.json` is missing or unreadable, the page shows "New-card count could not be read."

#### 9. `src/review.rs` (Modify)

*   **Type / Scope**: Popup load, the shown-today file, and the one-second tick.
*   **Proposed Changes**: Stop reloading the library through `export_text` and `accept_text`. Load notes through `load_library_notes`, in `seq` order. A missing memory row is not due at unix 0. `due_of` returns the memory row's `due_unix` when a row exists, and the pause defer when one exists. A card with neither is never-shown and is not placed in the due ordering.
    *   Read and write `data_dir/roots/<root_id>/new_today.json` next to `write_shown`, with a temp file in that directory and `rename`. Do not call `disk::atomic_write`. Do not add `src/new_today.rs`. The JSON object has `day` (the civil date of `unix + offset` from the tick, `YYYY-MM-DD`, with 1970-01-01 as day zero) and `count` (non-negative integer). It does not store `next` or `last_popup`. Those two values live in memory for the running process only. A missing file, a future day, a count that is not a non-negative integer, or a file that cannot be parsed does not stop the library from loading. Treat it as missing and show "New-card count could not be read" on the Notes page until the next opened new card rewrites it. The next local day replaces the object with that day and count 0, sets `next` to `new`, and clears `last_popup`. It does not add the previous count. Import does not read or write this file.
    *   On each tick, compute the cap from the library window and the gap `parse_root` already resolves (`gap_seconds` when present, otherwise `gap` minutes times 60). Convert start and end from minutes to seconds before counting. Popup instants are `start_sec + k * gap` with `k >= 0` and `start_sec <= t < end_sec`. A gap of zero, or a gap that produces no instant, admits no never-shown card. The shown-today integer is not that list.
    *   Remaining places are the smaller of `ceiling - count` and the number of instants `t` with `now <= t < end_sec`. Walk never-shown cards in `seq` order, across decks. Skip a deck whose own window is closed. A reversed pair is `ord` 0, then a review when one is eligible, then `ord` 1. Both new-card starts must satisfy `now <= t < end`. If no review is eligible, the two sides are consecutive new cards and both starts must still fall in the window. A pair that fails that check is skipped and does not block later notes. A side that already has a popup time is a review. Its mate, if never shown, counts as one.
    *   Keep `next` (`new` or `review`) and `last_popup` in memory only. A process start sets `next` to `new` and clears `last_popup`. When a reviewed card and a never-shown card are both eligible, follow `next`. `new` shows a new card. `review` shows a review. If the preferred kind is not eligible, show the other kind. If only one place remains and both are eligible, show the new card. After a new card is opened, increment `count`, set `next` to `review`, and set `last_popup`. After a review is opened, set `next` to `new`, set `last_popup`, and do not increment `count`. The library gap since `last_popup` must have passed before another popup in this process, in addition to that deck's own `next_allowed` for a reviewed card. The first popup of a process has no `last_popup` and may open when the window opens. A restart clears `last_popup`, so the wait since the previous popup is not applied. The configured gap is unchanged. The same never-shown card may open again that local day while `count` is under the cap.
    *   Write `new_today.json` only when a never-shown card is opened, and write only `day` and `count`. Do not write it from import. A reviewed card still writes memory and `shown.json` as it does now. Opening a never-shown card does not write a memory row until the user grades it. Before `save_grade` calls `session.answer` for a card that has no memory row, insert that `(guid, ord)` into the session deck's card list. Do not give it `due_unix` 0. The count is the open, not the grade. Dismissing it still counts toward `count`. The card remains never-shown. In this process the gap keeps it from opening again immediately. After a restart the wait is not applied, so that same card can open again the same local day if the count still has room.

#### 10. `src/session.rs` (Modify)

*   **Type / Scope**: Card pick.
*   **Proposed Changes**: `pick` stays the earliest due card inside its deck window with `now >= next_allowed`. It does not see never-shown cards. `review.rs` asks it for the review candidate and asks the sequence walk for the new-card candidate, then applies the alternation rule above. Do not give never-shown cards `due_unix` 0 to force them through `pick`. `answer` still returns false when `(guid, ord)` is not in the deck's card list. The insert in item 9 happens before that call. The memory row is written only after `answer` returns true.

#### 11. `src/lib.rs` (Modify)

*   **Type / Scope**: Public exports.
*   **Proposed Changes**: Export `load_library_notes` and any new error variant the batch needs, including the record-numbered parse errors and the three memory-guard errors. Do not export the portal type. The binary owns the portal call.

#### 12. `README.md`, `src/README.md`, and `examples/README.md` (Modify)

*   **Type / Scope**: Behavior the current docs already state.
*   **Proposed Changes**: Replace the inbox import description in `src/README.md` only. Do not add an inbox section to `README.md` or `examples/README.md`. State the chooser, the one publish, and the daily cap. State that `.csv` is accepted, that `html: true` still strips tags, and that export is still the notes text file at `data_dir/exports/{open root id}.txt`. Do not document a second export format. Update the `accept_text` error notes so a missing guid is `None` on a parsed row, not an empty `Guid`. `examples/accept.rs` and `examples/apply.rs` change only if a signature change stops them compiling. Do not add new counters to those CLIs.

#### 13. Tests in `src/format.rs`, `src/merge.rs`, `src/disk.rs`, `src/library.rs`, `src/review.rs`, and `src/session.rs` (Modify)

*   **Type / Scope**: Existing unit tests plus the new rules.
*   **Proposed Changes**: Keep `fixtures/basic.txt` and the current export round-trip. Rewrite `import_exports_one_deck_and_a_second_import_does_not_duplicate` and `rename_and_delete_deck_moves_notes` onto `plan_import` and `commit_import`. Add cases for a quoted comma and a quoted newline, a headerless sheet that stays unwritten until the plan is committed, a second import of the same guid that keeps deck, sequence, and memory, add-as-new that does not reuse `stable_guid`, a type change that refuses the batch, a package note with no deck that is skipped, a batch that fails on the second file and leaves both library files byte-identical, `seq` surviving a guid-sorted rewrite, a missing `seq` column backfilled once, the 9:00–18:00 and 45-minute cap equal to 12 after the window is converted to seconds, a seconds-level gap using `gap_seconds` rather than the minute field, a missed day resetting the count to 0, and a deck whose hours do not overlap the library window being named on the plan. Also assert: files summing over 32 MiB, a package collection over 64 MiB, a library that would pass 20,000 notes, an unclosed quote naming logical record 1 and writing nothing, a guid and a first field that point at different notes refusing the batch, Update adding a row whose first field matches nothing, a failed deck rename restoring `collection.anki21` from the backup and leaving `decks.json` unchanged, and a dismiss incrementing `count`, writing no memory row, and the same card opening again after a restart only while `count` is under the cap. The alternation test expects, when a due review and a never-shown card are both eligible at process start: first popup a new card, second popup that review. A reversed pair that cannot take two places does not block the next note. Delete `inbox_lists_tsv_and_skips_csv`. Do not import `inbox/` from a startup test.

### Verification Plan

*   **Compilation/Build**: `cargo build`
*   **Unit Tests**: `cargo test`
*   **Static Analysis & Linting**: `cargo clippy --all-targets -- -D warnings` if clippy is already used in this repo. Do not add a lint config for this feature.
*   **Test Coverage Requirement**: None as a percentage. The cases in item 13 must pass.
*   **E2E/Integration**: With the app running, choose one named `.csv` and one named `.apkg` from the portal, cancel once and confirm the library files are unchanged, then confirm and check the Notes page counts and the export path. When a due review and a never-shown card are both eligible at process start, the first popup is the new card and the second popup is that review.

--------------------------------------------------------------------------------

*Drafted with EGM*
