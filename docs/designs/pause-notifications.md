# Pause notifications from the tray

*   **Author:** Talha
*   **Status:** Draft
*   **Date:** 2026-12-01

--------------------------------------------------------------------------------

## Overview

The corner review card opens on a timer and sits on the top layer of the screen. During a meeting or a screen share, that card is visible to everyone on the call. The tray menu today can open the library window or quit. It cannot stop the card.

This design adds a pause control to that menu. While pause is on, the corner card stays off the screen, including after the app quits and starts again. The tray keeps showing that cards are paused, so a pause left on after the meeting is visible. Resume asks once, in the tray, about the card that was on screen, and about cards that came due during the pause. The user can review that set now, or move only that set to one day later without changing how well those cards are remembered.

## The Problem

A due card opens by itself in the corner the user picked. The app checks every second, and the only way to stop a due card from coming back is to answer it. Answering writes a grade and a new due time. Closing the card does not. The next check opens it again.

That is the wrong action in a meeting. The user needs the card gone for the length of the call, then a choice about the cards that would have appeared. They do not need the app to pretend those cards were answered.

A pause that is not yet saved brings the card back if the app is quit or crashes and then starts again. A pause that is saved stays on until Resume, including past the end of the meeting. The tray has to keep saying that cards are paused, or the user can forget and the corner stays empty until Resume.

## Goals

*   The user can pause and resume corner cards from the tray menu.
*   While pause is on, no later corner card opens. The open corner card closes, except when that card already has a saved grade and the shown-deck file still needs a rewrite. If that rewrite fails, the card stays up and pause does not start. A successful rewrite finishes that card and leaves it out of the set. The user can pause again after a failed rewrite succeeds.
*   While the hold is paused or asking, the app writes no grade and no due time. A Yes sitting writes a grade and a new due time only for a card the user answers.
*   Pause is saved with the library. Quit and a later launch leave that library paused until the user resumes. The sitting itself is not saved. After a relaunch, Resume builds the set again from the pause start, the shown card, and the due times then loaded.
*   A missing file means cards are not paused. An unreadable `pause.json` still opens the library, keeps the corner off, and shows the paused tray until Resume. Resume deletes that file, returns to running, and moves no due time. Side entries that lived only in that file are gone. A failed save on the pause click is a different case: the previous state stays, and the card stays up.
*   The tray icon stays on the bar. While paused or draining, the menu is Open, Resume, Quit, and the tooltip is `Cards are paused`, including after a relaunch. Draining does not add a fourth menu.
*   On resume, the tray asks once about the pause set. The set is the card that was on screen at the pause click, unless that card was already graded, plus cards whose due time falls inside the pause. The question is skipped when that set is empty.
*   Yes reviews that set one card at a time, back to back, with the controls each card already uses. After the set, other cards wait for their own time.
*   Choosing No writes one due time for that set, 86400 seconds after the click. Memory and the deck's quiet gap stay unchanged. Cards that have never been graded do not gain a memory row.
*   Cards outside the set keep their stored time, and they stay hidden until the question is answered and, if the answer is yes, until that sitting is finished (the back-to-back review of the set).
*   Switching library before the question is answered writes nothing. Every library's corner cards stay hidden until the question is answered. The question names the library the set belongs to. This hide-every-library rule lasts while the process is alive. After quit, only the library whose `pause.json` says paused stays quiet. Opening another library on the next launch does not restore the hold and does not scan other roots.
*   A second pause during the question or the sitting keeps the remaining cards and extends the hold. It does not start a second pause inside the first.
*   If the one-day write fails, no card in the set changes, and the tray still offers the same two actions.

## Non-Goals

*   Detecting a meeting, a screen share, or the microphone.
*   Turning pause off after a timer.
*   Recording Again, Hard, Good, or Easy for a card the user did not answer.
*   Changing how many days of elapsed time are passed into scheduling.
*   Adding a remote tracer, a metrics pipeline, or a disk write on every one-second check.
*   Changing the columns of the memory table, the shape of the shown-deck file, or the Anki export.
*   Putting a pause button on the corner card.
*   Hiding or closing the library window as part of pause.

## Risks & Mitigations

*   A pause click that fails to rename `pause.json` does not start pause and leaves the open card up.
*   An unreadable `pause.json` stays paused until Resume deletes it and moves no due time. Side entries in that file are lost.
*   The one-day change is one database commit, then the `pause.json` save. If the database write fails, nothing changes and the question stays. A crash after the database write and before the `pause.json` save leaves the question up. A later decline skips a memory row whose due time no longer matches the value captured when the set was built.
*   The Yes sitting has no cap. The user reviews every card in the set.
*   Quit during a sitting drops the in-memory queue. The pause mark remains. Resume after relaunch builds the set again. It does not continue the old index.
*   While this process is alive, every library's corner stays hidden. After quit, only the library that owns `pause.json` stays quiet.

## Open Questions

None. Later sections record how the app does that work. They do not reopen these goals.

## Technical Plan (Architecture)

Pause is a gate in front of the one-second tick, plus a small record beside the library. The tick is what opens the corner card. Closing the card only clears the open slot, so the next tick opens the same card again. The gate stops that selection. Answering a card stays the only path that writes a grade.

The app holds one study state, next to the review session and separate from the library window. `Review` stores that one hold. The tick, the tray, and due lookup all read it.

*   **Running.** The tick selects a card the way it does today.
*   **Paused.** The tick does not select a card and does not open the corner. The saved record stores the pause start and the identity of the card that was on screen, if any. Identity is deck, guid, and ord. `guid` and `ord` are the pair already stored on a memory row: the note id and that card's ordinal.
*   **Asking.** The resume set is already built, in memory. The corner stays closed. The tray menu holds the two choices.
*   **Draining.** The user chose to review the set. The corner shows those cards one at a time, from the in-memory list, not from the ordinary picker. Draining uses the paused menu.

The ordinary picker still returns one card: the earliest due card whose deck is inside its hours and past its quiet gap. The quiet gap is `next_allowed` in the shown-deck file. The picker is not used to build the pause set, and it does not run during Paused, Asking, or Draining. While paused or asking, a blocked tick closes an open corner card and does not call the picker. While draining, a blocked tick does not call the picker and does not close the card the sitting opened.

```text
tray click
    |
    v
study state ----blocks----> one-second tick ----> picker ----> corner card
    |
    +-- Paused: record start and the card on screen, then close the corner
    |
    +-- Asking: tray menu asks about the stored set
    |         yes --> Draining (corner shows that list, back to back)
    |         no  --> one due instant for that set, then Running
    |
    +-- Draining: grade writes memory for the card on screen
                  queue empty --> one quiet gap per deck, then Running
```

### Pause

The tray gains a pause action between Open and Quit. The click copies the open card's identity, writes `pause.json`, and only then closes the corner.

If that card already has a saved grade and is only waiting for the shown-deck file to be rewritten, the pause finishes that rewrite and does not schedule the card again. If that rewrite fails, the card stays up and pause does not start. The corner stays visible until the owed rewrite succeeds, because closing it would drop the quiet gap. A successful rewrite finishes that card and leaves it out of the set. If the rewrite succeeds and the pause-file save then fails, that card may close, and pause still does not start. Otherwise a failed pause-file save leaves the previous state and does not close the card.

The record is a new `pause.json` in that library's root directory, next to `shown.json`. It is written by a temp file in that directory and then `rename`, the same way `review.rs` `write_shown` writes `shown.json`. It is not stored in `memory.sqlite`, `shown.json`, `decks.json`, `root.json`, or the Anki export. A missing file means Running. A file that cannot be read does not stop the library from loading. The study state stays Paused, the corner stays off, and the tray shows the paused menu, until Resume. Resume deletes that file, returns to Running, and moves no due time. Side entries that lived only in that file are gone.

The file stores the pause mark, the original pause start, the shown card, and ungraded side entries. It does not store the built set or the next index. Those live in memory for this process. A second pause and a library switch happen in that process, so they keep the remaining sitting. Quit drops the sitting. The next launch reads `pause.json` before the first tick and stays paused. Resume builds the set again.

After No, `pause.json` may remain with no phase and only side entries. The next launch is running, and those entries still supply due times for cards with no memory row. Delete the file only when the phase is clear and the side list is empty.

### What the tray shows

The tray icon stays active, because this bar hides a passive icon. The tray thread still does not see the library window or the card. It reads the face the app sets, and refreshes the menu and the tooltip when the face changes. Today the status-notifier handle is kept after spawn and the menu is fixed, so a label change has no path back to the bar until that thread can send an update.

There are three faces. Running shows Open, Pause, Quit. Paused and draining show Open, Resume, Quit, and the tooltip `Cards are paused`. Asking shows the count and the library name. One action reviews that many cards now. The other action's label says tomorrow, and it says the decline does not change how well the cards are remembered. Tomorrow is the menu label. The due instant is the click plus 86400 seconds, then the next open hour. Leaving the menu without choosing writes nothing. The corner card is not the question. Pause remains available in the Asking menu.

### Resume set

The set is built once, at the resume click, from the paused library's cards. It contains the card that was on screen at the pause click, unless that card was already graded, plus cards whose stored due instant is after the pause start and at or before the click. The same card is not listed twice. Sameness is deck, guid, and ord. Cards that were already due at the pause start, and were not on screen, stay out of the set. A card with no memory row is due at unix 0, so it enters the set only when it was the card on screen.

An empty set returns to Running and deletes the pause file when the side list is also empty. No question is shown.

Until the question is answered, and until a Yes sitting finishes, the tick does not open any corner card. That includes cards outside the set, and it includes every library if the user switches library first. Switching library writes no due times. The set stays with the library that was paused. The other library's rows are not rewritten. This hide-every-library rule lasts while the process is alive. After quit, only the paused library's file is the gate.

A second pause during Asking or Draining goes back to Paused in memory. It keeps the original pause start and the remaining cards. It does not build a second set and it does not ask a second question. Cards that come due during that extra hold stay off screen. They are not added to the set. When the user resumes again, the same question or the same remaining sitting returns. Resume of an in-memory sitting whose index is not zero opens that next card. It does not ask again.

### Yes

Draining opens the next stored identity even when the hours or the quiet gap would hide it. The card that was on screen comes first, when it is in the set. Each card starts on its front. A revealed answer or a half-picked choice from before the pause is not restored.

The answer buttons stay the ones that card already uses. A prompt card uses Show answer, then Again, Hard, Good, and Easy. A choice card uses its choice list and Continue. The grade path runs as it does today, including elapsed time of zero, and writes that card's memory and its new due time. A card answered Again can be due again soon. That new due time is not part of this sitting. Quit drops the sitting. Resume after relaunch builds the set again from the pause start, the shown card, and the due times then loaded. A card graded before the quit is not kept by index. If its new due time still falls inside the pause window, it can enter that new set.

Those grades do not move the quiet gap. The quiet gap is `next_allowed` in the shown-deck file. When the queue is empty, one `write_shown` records `next_allowed` for each deck that had a graded card in the sitting, using that deck's own gap. A failed write uses the shown-file retry a normal grade already uses. After that, the picker runs again for every other card.

### No

No does not call scheduling, does not store a grade, and does not move the quiet gap.

For a card that already has a memory row, one rewrite of `memory.sqlite` changes `due_unix` and copies stability and difficulty unchanged. The new instant is the same for every card in the set: the click plus 86400 seconds. A row whose due time no longer matches the value captured when the set was built is left alone, so a later decline does not move that row a second time. The in-memory due time the picker reads is updated to the same instant. `last_grade` stays as it was.

For a card with no memory row, the one-day instant is stored in `pause.json` and read when the due time is looked up. No memory row is inserted. A later real grade removes that side entry. A memory row always wins over the side entry, including when the row's due time is `0`. A new side entry replaces an older one with the same deck, guid, and ord.

The database rewrite is one commit for the memory rows in the set. Then `pause.json` is saved with the side entries and a cleared question. The pause question is cleared only after both have succeeded. If the database write fails, no due time in the set changes, and the tray still offers the same two actions. A crash after the database commit and before the `pause.json` save leaves the question up. There is no journal and no startup repair. The captured due time is what makes the later decline skip a row the first commit already moved.

The daily hours still decide when that instant becomes a visible card. A click at 19:00, with hours that end at 18:00, does not show the card at 19:00 the next day. It shows it in the next open hour after that instant.

### What is written, and what is logged

The tick writes nothing while pause is on. The resume set is a scan of due times already loaded with the paused library.

The program has no tracer. A successful pause save, a successful resume save, and a successful decline save are single lines on the process's error stream, the same place a tray spawn failure is already reported. A failed save writes no line. The line includes the library, the state, and the unix time of that click. It is not a metrics pipeline and not a per-second journal.

## Alternatives Considered

### Store a grade when the card is paused

*   **Pros**: The answer buttons already know how to move a due time. A one-day label would look like the interval an answer button shows.
*   **Cons**: A stored answer changes stability and difficulty for a card the user did not answer. The next real review then treats the meeting as a study event.
*   **Reason for Rejection**: A meeting is not a review. Pause writes nothing. Only a declined set moves, by one day from that click, and its memory stays unchanged.

### Delay every card, including cards that are not due yet

*   **Pros**: One rule covers the whole library. There is no set to define.
*   **Cons**: A card that was not going to appear during the meeting still jumps a day. The pause becomes a schedule edit for cards the user was not protecting.
*   **Reason for Rejection**: Only the card on screen, and cards that come due during the pause, are in the set, and only a decline moves them.

### Count the one-day wait from each card's old due time

*   **Pros**: Each card keeps its own place in line. A pause that lasts several days can keep adding days so the card never becomes due while pause is still on.
*   **Cons**: The wait depends on a time that has already passed. A long pause stacks extra days the user did not choose. Two cards declined together can land on different days.
*   **Reason for Rejection**: The wait starts at the decline click, once, and every card in the set uses that same instant.

### Let resume mean the picker shows whatever is already due

*   **Pros**: One flag in front of the tick, plus a menu label, keeps the corner off screen and writes nothing. There is no recorded set and no second due time.
*   **Cons**: A card that came due during the pause is already late. The next tick after resume puts it back on the shared screen. The user gets no choice to review that set or to move it a day.
*   **Reason for Rejection**: Not chosen. The confirmed behavior asks once, then either reviews the pause set or moves it one day. This is the alternative that was not chosen.

### Put the resume question on the corner card

*   **Pros**: The corner card is the only surface that already asks the user something. No new tray wording is required.
*   **Cons**: The corner card is the surface the user is trying to keep off the shared screen. Showing it at resume puts a card on the share again. Closing it today saves nothing, so a dismiss would not answer the question.
*   **Reason for Rejection**: The question stays in the tray. The corner stays hidden until the user chooses to review.

### Store the pause flag or the one-day due inside the memory database or the shown-deck file

*   **Pros**: Those files already exist beside the library. No new filename is required.
*   **Cons**: Both files are rewritten in full by today's writers. A new column or a new field makes an existing library fail to open. An older build that rewrites the file drops the extra data. A due time stored as a memory row invents stability and difficulty for a card that has never been graded.
*   **Reason for Rejection**: Pause lives in a new `pause.json` beside the library. A card with a memory row changes only its due instant. A card with no row does not gain one.

### Mark the tray icon passive while paused

*   **Pros**: The icon itself would show that notifications are quiet, without a new label.
*   **Cons**: This bar omits passive icons. The icon would leave the bar, and the user would have no way to resume.
*   **Reason for Rejection**: The icon stays active. Paused is a menu label and a tooltip.

### Let pause die when the process quits

*   **Pros**: A forgotten pause cannot survive a relaunch. The next launch returns to ordinary timing with no file to repair.
*   **Cons**: Quit or a crash during the meeting starts a process that opens the corner card again on the shared screen.
*   **Reason for Rejection**: A relaunch during the meeting must stay quiet. The tray keeps showing that cards are paused, so a forgotten pause is visible after that relaunch.

--------------------------------------------------------------------------------

## Detailed Implementation Plan

Do this work in order. Do not add a crate. Do not change `memory.rs`, the FSRS call, `elapsed_days`, the memory table columns, the schema of `shown.json`, `decks.json`, `root.json`, the Anki export, or `desk.rs`. Do not store pause state in `shown.json`. The existing writer still rewrites that file on a normal grade and once at the end of a Yes sitting.

### 1. `src/pause.rs` (Create)

*   **Type / Scope**: Binary module. `main.rs` gains `mod pause;`. It is not exported from `src/lib.rs`.
*   **Proposed Changes**: Own the study state and the `pause.json` file. The library window stays in `desk.rs`.

    The file lives at `data_dir/roots/<root_id>/pause.json`. Write it with a temp file in that directory and `rename`, the same way `review.rs` `write_shown` writes `shown.json`. Do not call `disk.rs` `atomic_write`. That function is private and is for `memory.sqlite` and `collection.anki21`. Escape `deck` and `guid` the way `review.rs` `json_string` escapes a deck name. Copy that logic into `pause.rs`. Do not call `json_string` or `disk.rs` `json_escape`; both are private. A quote in a deck name must still parse as version 1. Parse scalar fields with an in-memory SQLite `json_extract`, and parse `defer` with `json_each`, the way `review.rs` `parse_shown` reads an array. Do not cite `parse_root` for the array. Do not add a JSON crate.

    Schema, version 1. The file does not store `set` or `index`.

    *   `version`: number `1`. Any other version is unreadable.
    *   `phase`: `paused`, or absent. Absent when the file exists only to hold defers. `asking` and `draining` are in-memory phases and are not written. `save` writes `phase: paused` whenever the in-memory phase is `paused`, `asking`, or `draining`.
    *   `start_unix`: integer. The original pause click. A second pause does not change it.
    *   `shown`: `null`, or `{deck, guid, ord}` copied before the corner closes. Omit this card from the set when its open state was `memory_only` and the shown rewrite succeeded.
    *   `defer`: array of `{deck, guid, ord, due_unix}` for cards that have no memory row. This array survives after `phase` is cleared.

    The in-memory hold also has `set`, `index`, and the root id. `set` is an array of `{deck, guid, ord, captured_due}`. It is empty until the first resume click in this process builds it. Order is the shown card first, then remaining cards by `(due_unix, guid, ord)` ascending. `index` is the next set entry to show. `0` until draining starts. Quit drops `set` and `index`.

    Missing file means running, with no defers. A file that cannot be parsed, or whose version is not `1`, loads as paused and corrupt. It does not fail `load_state`. `on_resume` of a corrupt hold returns running and does not delete the file. `main` deletes it. That resume moves no due time. `load` accepts version 1 with no `phase` and a `defer` array. That hold is running, and the defers apply. `save` writes that shape. `save` is not used for running with an empty defer list. `delete_if_idle` removes the file in that case.

    Public behavior of this module, so `main.rs` does not re-decide the phase transitions:

    *   `load(dir) -> Hold`.
    *   `save(dir, hold) -> Result`. Failure leaves the previous file bytes in place. `save` writes only the durable fields above.
    *   `on_pause(hold, now, shown_or_none) -> Hold`. If `hold` is already `asking` or `draining`, keep `start_unix`, `set`, `index`, and `defer`, and set the in-memory phase to `paused`. Otherwise start a new hold at `now` with that shown identity and an empty set.
    *   `on_resume(hold, now, cards) -> Hold`. Corrupt becomes running. If the in-memory phase is `paused` and `set` is empty, build the set from `cards`: include `shown` when it still resolves and it was not a finished `memory_only` card, plus every card whose `due_unix > start_unix` and `due_unix <= now`, deduped by `(deck, guid, ord)`. Empty set becomes running. Non-empty set becomes `asking`. If `phase` is `paused` and `set` is already non-empty, return to `asking` when `index` is `0`, otherwise return to `draining`.
    *   `on_yes(hold) -> Hold` sets the in-memory phase to `draining`.
    *   `on_no(hold, now, has_row) -> (Hold, updates)`. `has_row` is one flag per set entry from `index` to the end, supplied by the caller from the hold root's loaded rows. An entry with a row is a memory update `(guid, ord, captured_due, now + 86400)`. An entry with no row is appended to `defer`, replacing any earlier defer with the same deck, guid, and ord. `on_no` does not call sqlite and does not clear `phase`. The returned hold stays `asking`.
    *   `after_grade(hold) -> Hold` increments `index`. At the end, clear `phase`, `set`, `shown`, and `index`. Keep `defer`.
    *   `forget_defer(hold, guid, ord) -> Hold` removes that defer entry.
    *   `blocks_corner(hold) -> bool` is true for `paused`, `asking`, `draining`, and corrupt.
    *   `delete_if_idle(dir, hold)` removes the file when `phase` is clear and `defer` is empty.

    A card id that no longer resolves is skipped when the set is built and when it is shown. Skipping does not fail set build. When the entry at `index` does not resolve, advance `index` and open the next entry. When none remain, run the end-of-queue gap write, clear the hold, and `delete_if_idle`.

### 2. `src/disk.rs` (Modify)

*   **Type / Scope**: Library persistence.
*   **Proposed Changes**: Add `write_due_times(root, updates) -> Result<(), DiskError>`. `updates` is a list of `(guid, ord, captured_due, new_due)`. Read every memory row once. For each update, if a row exists and its `due_unix` still equals `captured_due`, set `due_unix` to `new_due` and leave `stability`, `difficulty`, and `stability_fast` as they are. If the row is missing or `due_unix` differs, skip it. A skipped row is still `Ok`. `Err` means the file was not rewritten. Write `memory.sqlite` once through the existing `atomic_write`. Do not insert a row. Export the function from `src/lib.rs` next to `write_memory_row`. `write_memory_row` stays the grade path.

### 3. `src/lib.rs` (Modify)

*   **Type / Scope**: Crate exports.
*   **Proposed Changes**: Export `write_due_times` and no pause type. Example binaries keep their current imports.

### 4. `src/session.rs` (Modify)

*   **Type / Scope**: In-memory schedule.
*   **Proposed Changes**: `Session::answer` gains `move_gap: bool`. A normal grade passes true and sets `next_allowed` with `saturating_add`, as today. A queue grade passes false: it sets that card's `due_unix` and `last_grade` and does not change `next_allowed`. Add `set_due_unix(deck, guid, ord, due) -> bool`. It sets that card's `due_unix` only and returns whether the card was found. A decline uses it. A decline does not call `answer`. Add `arm_gaps(decks, now)`. It sets `next_allowed` to `now` plus that deck's own gap, once per named deck, including a deck whose gap overrides the root. `Deck.gap` stays private. The code uses `saturating_add`, not a bare add. Add a test that two queue `answer` calls leave `next_allowed` unchanged, and that one later `arm_gaps` changes it once per deck.

### 5. `src/review.rs` (Modify)

*   **Type / Scope**: Review session and due lookup.
*   **Proposed Changes**:
    *   `due_of` gains the defer list. A memory row wins whenever the row exists, including when `due_unix` is `0`. A defer applies only when no memory row exists. `load_state` reads `pause.json` through `pause::load`, stores that hold on `Review`, and passes `defer` into `assemble` before cards are built. A real grade that returns `Save::Done` calls `forget_defer` for that guid and ord and rewrites `pause.json` when the defer list changed.
    *   `save_grade` grows a gap flag. The normal flag calls `Session::answer` with `move_gap` true, then `write_shown`, as today. The queue flag calls `schedule`, `answer` with `move_gap` false, `write_memory_row`, and `upsert_row`, and updates `Loaded.rows` before the next grade in the sitting. It does not call `write_shown`. A failed shown write does not call `after_grade`. `Save::MemoryOnly` is the shown-file failure of a normal grade and of the one `write_shown` at the end of a Yes sitting. The existing `retry_shown` path retries that file. There is no second retry.
    *   When the queue empties, call `arm_gaps` for each deck that had a graded card in the sitting, then one `write_shown`. Do not call that pair again on a later tick.
    *   `Review` stores the one `Hold` and the root id it belongs to. `main` does not keep a second copy. `load` replaces session cards but does not drop a hold whose root id differs from the library just loaded. `blocks_corner` stays true. The hold keeps the card faces needed to open its set. The other library's rows are not passed to `on_no`, `on_resume`, or `write_due_times`. A grade writes the hold's root.
    *   `open_set_entry(index)` opens that set entry's `(deck, guid, ord)` from the faces kept for the hold's root, on the card's front, and discards a pre-pause reveal or choice. It does not call `Session::pick`.
    *   On pause, if the open card is `memory_only`, call the existing shown retry first. On failure, leave the card open and do not call `on_pause`. On success, that card is finished and is not put in `shown`. Then `pause::save`. Only a successful save starts the hold.
    *   `tick` is unchanged. The caller stops calling it while `blocks_corner` is true. When the hold ends, clear `open` if the card on screen belongs to a root that is no longer loaded.

    Tests in this file:

    *   A card due before `start_unix`, and not shown, is absent from the set. A card due inside `(start_unix, now]` is present. The shown card is present even when its due time is before `start_unix`, unless it was a finished `memory_only` card. A card with no row is present only when it was shown. Two cards with the same guid and ord in different decks are both present.
    *   `on_no` on a card with no row adds a defer, replaces an older defer with the same deck, guid, and ord, and does not call `write_memory_row`. The returned phase is still `asking`. `due_of` then returns `now + 86400` only after the caller has stored that defer. A later `Save::Done` removes the defer, and the memory row wins even when its due time is `0`.
    *   A unit test of `on_no` checks the returned updates and that `phase` is still `asking`. `on_no` does not call `write_due_times`. The test that a failed write leaves the hold in `asking` is a test of the `ShowTomorrow` sequence, not of `on_no`. A row whose `due_unix` no longer equals `captured_due` is unchanged, and that skip is `Ok`.
    *   A queue grade updates `Loaded.rows` before the next grade. Two queue grades leave `next_allowed` unchanged. The one `write_shown` at the end records each graded deck's gap.
    *   A second `on_pause` during `asking` or `draining` keeps `start_unix`, `set`, and `index`.
    *   `load` of another root id while `asking` leaves the first hold in place. A same-root reload keeps the in-memory hold and does not replace it from disk.

### 6. `src/tray.rs` (Modify)

*   **Type / Scope**: Status notifier.
*   **Proposed Changes**: Extend `TrayEvent` with `Pause`, `Resume`, `ReviewNow`, and `ShowTomorrow`. `Open` and `Quit` stay. `status()` stays `Status::Active`.

    `TrayHandle` gains `set_face(Face)`. `Face` is `Running`, `Paused`, or `Asking { count, library }`. There is no draining face. Draining uses the `Paused` menu. The tray thread keeps the ksni handle it already spawns. `set_face` sends the face to that thread, and the thread calls the handle's update so the shell re-reads the menu and tooltip.

    Menu and tooltip, top to bottom:

    *   `Running`: Open, Pause, Quit. Tooltip description `Open, pause, or quit`.
    *   `Paused`: Open, Resume, Quit. Tooltip description `Cards are paused`. Draining uses this menu.
    *   `Asking { count, library }`: Open, `Review {count} cards from {library} now`, `Show {count} cards from {library} tomorrow without changing how well they are remembered`, Pause, Quit. Tooltip description `Cards are paused`.

    `{library}` is the root id of the hold. `{count}` is the number of set entries from `index` to the end. Activate (left click) still emits `Open` and does not pause or resume.

    Replace the tests that expect tooltip `Open or quit` and a two-item menu. Assert the three faces, the four new events, and that `status()` is still `Active`.

### 7. `src/main.rs` (Modify)

*   **Type / Scope**: Daemon update loop.
*   **Proposed Changes**:
    *   `Message::Tick` calls `open_due` only when `review.blocks_corner()` is false. While paused or asking, `Tick` closes the corner popup if one is open and does not call `review.tick`. While draining, `Tick` does not call `review.tick` and does not close the card the sitting opened.
    *   Before the first tick, after `review.load`, store `pause::load` for that root into `Review` and call `tray.set_face`. A missing file sets `Running`. A paused or unreadable file sets `Paused`. Draining is not a saved phase.
    *   `TrayEvent::Pause` runs the shown retry when the open card is `memory_only`. If that retry fails, stop. Do not call `on_pause`. If it succeeds, that card is finished and is not stored in `shown`. Then store `on_pause` into `Review` and `pause::save`. Only if the save succeeds, close the corner and set the face to `Paused`. If the save fails and the shown retry did not run, leave the previous state and do not close the card. If the shown retry succeeded and the save then fails, that finished card may close, and pause does not start.
    *   `TrayEvent::Resume` runs `on_resume` with the hold's cards and `unix_now`, and stores the result into `Review`. Those cards are the loaded cards only when the loaded root is the hold's root. An empty set calls `delete_if_idle` and does not save. A corrupt hold returns running, `main` deletes the file, and the face is `Running`. A built set sets `Asking` and does not open the corner. An in-memory index that is not `0` returns to draining, sets the `Paused` face, and calls `open_set_entry`.
    *   `TrayEvent::ReviewNow` requires `asking`, stores `on_yes`, saves, sets the face to `Paused`, and calls `open_set_entry`. The card starts on its front.
    *   `TrayEvent::ShowTomorrow` requires `asking`. Call `on_no` with the hold root's row flags, then `write_due_times` once. On `Err`, save nothing, leave `asking`, and leave every due time as it was. On `Ok`, call `set_due_unix` for each updated row, store the defers on the hold, clear `phase`, `set`, `shown`, and `index`, keep `defer`, and save. If that save fails, the dues are already written and the question stays up. A later decline skips rows whose due time no longer matches `captured_due`. Then set the face from the hold.
    *   A grade while `draining` uses the queue flag. On `Save::Done`, `after_grade`. If the entry at `index` does not resolve, advance `index`. If the queue remains, `open_set_entry`. If none remain, `arm_gaps`, one `write_shown`, `delete_if_idle` on the hold's root, and set the face from the library that is loaded now: `Paused` if that root's own `pause.json` blocks the corner, otherwise `Running`. A failed `write_shown` does not call `after_grade` and uses `retry_shown`.
    *   `reload_study` while `blocks_corner` loads the other library's cards for the window and does not replace the hold, does not rebuild the set, and does not call `open_due`. The tray face keeps naming the hold's root id. A grade or a decline writes the hold's root. A same-root reload keeps the in-memory hold.
    *   On a successful pause save, a successful resume save, and a successful decline save, write one line to stderr: `pause root=<id> phase=<phase> unix=<unix> count=<n>`. `count` is the number of set entries from `index` to the end, or `0` when the set is empty. `phase` is `running` when the phase is absent. `unix` is the time of that click. No line when the save fails. No line on the one-second tick.

    The desk view is unchanged. Pause does not open or close that window.

### 8. `src/README.md` (Modify)

*   **Type / Scope**: Crate surface notes.
*   **Proposed Changes**: Add `pause.rs` to the module list. Extend the `TrayEvent` line with `Pause`, `Resume`, `ReviewNow`, and `ShowTomorrow`. Note that `status()` stays `Active`. A missing `pause.json` leaves the library running. An unreadable one does not fail the library load; Resume deletes it. Note `Session::answer`'s `move_gap` flag, `set_due_unix`, `arm_gaps`, and `write_due_times`.

### 9. `README.md` (Modify)

*   **Type / Scope**: Blueprint side effects.
*   **Proposed Changes**: In Global Side Effects, add that a pause writes `data_dir/roots/<root_id>/pause.json` and may rewrite `due_unix` values in `memory.sqlite` only on the decline path. A missing `pause.json` changes nothing.

### 10. `docs/session.md` (Modify)

*   **Type / Scope**: Startup note.
*   **Proposed Changes**: Add one sentence after "Quit on the control card does.": a pause saved in the running root is still on when autostart launches the binary again, and the tray tooltip reads `Cards are paused` until Resume.

### 11. `.cursor/skills/verify-retention-popup/features/pause.md` (Create)

*   **Type / Scope**: Manual verification recipe. Follow the four H2 sections required by `features/README.md`.
*   **Proposed Changes**: Title `Pause`. One paragraph: the tray can keep the corner card off screen, including after a relaunch. Resume asks once. One action reviews the missed cards. The other moves them. A card whose due time is one day after the click does not open while outside the fixture hours. Sub-features: `pause-hides` (Pause closes the corner and the next seconds do not open it), `pause-tooltip` (tooltip is `Cards are paused` and the icon is still present), `pause-relaunch` (quit and launch, card still absent, tooltip still paused), `pause-review` (Resume, then `Review N cards from <id> now`, cards appear one after another without the gap), `pause-tomorrow` (the other menu action, card absent, and a card due one day after the click does not open while outside the fixture hours). Modify `features/README.md` and add the feature to its list. The tray clicks in this recipe are done by hand. `verify-popup` checks the corner surfaces only.

### 12. Files that stay untouched

*   `src/memory.rs`, `src/desk.rs`, `src/editor.rs`, `src/delivery.rs`, `src/merge.rs`, `src/format.rs`, `Cargo.toml`, `examples/`, and `vendor/`.

### Verification Plan

*   **Compilation/Build**: `cargo test` compiles the crate and the tests.
*   **Unit Tests**: The tests live in the files named in steps 4, 5, and 6. Required cases are the set rules, the no-row defer, the one-shot due rewrite, the skipped mismatched row, the failed decline leaving `asking`, the queue gap, the second pause, the library switch holding the first root, the three tray faces, and `Status::Active`. The decline test fails if `Session::pick` still returns one of those cards inside the hours.
*   **Static Analysis & Linting**: Do not add a lint tool. The verification command is `cargo test`.
*   **Test Coverage Requirement**: None beyond those cases. There is no coverage gate in this repo.
*   **E2E/Integration**: Run the `pause` recipe in `.cursor/skills/verify-retention-popup/features/pause.md`. Tray clicks are done by hand. `verify-popup` checks the corner card on a process that recipe started. A card visible on the share during `pause-hides` or `pause-relaunch` fails the recipe.

--------------------------------------------------------------------------------

*Drafted with EGM*
