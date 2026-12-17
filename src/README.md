# src

## Overview

`src` is the `retention-popup` crate and has no subdirectories. `lib.rs` re-exports note identity, text and `.apkg` import, in-memory merge, FSRS scheduling, per-deck show times, and on-disk root storage. `main.rs` is the program entry: it claims a pid file, then runs an iced layer-shell daemon for the library desk, the review card, and a StatusNotifierItem tray. The other files here are that program's desk state, editor, host selection, catalog, markdown subset, review session, pause.rs, and tray.

## Interface

- [lib.rs:pub use delivery] re-exports `DeckDelivery`, `Delivery`, `DueCard`, `Gap`, `Show`, `Window`, `per_deck_shows`.
- [lib.rs:pub use disk] re-exports `DiskError`, `DueUpdate`, `MemoryRow`, `Root`, `export_apkg`, `export_text`, `import_apkg`, `import_text`, `map_notes`, `memory_rows`, `open_root`, `retain_notes`, `write_due_times`, `write_memory_row`.
- [lib.rs:pub use format] re-exports `FormatError`, `accept_apkg`, `accept_path`, `accept_text`.
- [lib.rs:pub use memory] re-exports `Grade`, `Scheduled`, `grade_choice`, `schedule`.
- [lib.rs:pub use merge] re-exports `ApplyReport`, `Library`, `apply_apkg`, `apply_text`.
- [lib.rs:pub use model] re-exports `Choice`, `ChoiceId`, `DeckName`, `Guid`, `Import`, `Note`, `NoteBody`.
- [main.rs:main] is the binary entry and returns `iced_layershell::Result`.

- [delivery.rs:Window] `Window::new(start, end) -> Option<Window>`.
- [delivery.rs:Gap] `Gap::new(minutes) -> Option<Gap>`, `Gap::minutes`.
- [delivery.rs:Delivery] public fields `window` and `gap`.
- [delivery.rs:DeckDelivery] variants `Inherit` and `Override(Delivery)`.
- [delivery.rs:DueCard] public fields `name`, `deck`, `due_minute`, `learning_left`.
- [delivery.rs:Show] public fields `minute`, `deck`, `card`.
- [delivery.rs:per_deck_shows] `per_deck_shows(cards, decks, root) -> Vec<Show>`.

- [disk.rs:DiskError] variants `RootId`, `RootHeader`, `Io`, `Format`, `Sqlite`, `Zip`, `Json`.
- [disk.rs:Root] directory handle returned by `open_root`.
- [disk.rs:MemoryRow] public fields `guid`, `ord`, `stability`, `difficulty`, `stability_fast`, `due_unix`.
- [disk.rs:open_root] `open_root(data_dir, root_id) -> Result<Root, DiskError>`.
- [disk.rs:import_text] `import_text(root, text) -> Result<ApplyReport, DiskError>`.
- [disk.rs:import_apkg] `import_apkg(root, bytes) -> Result<ApplyReport, DiskError>`.
- [disk.rs:export_text] `export_text(root) -> Result<String, DiskError>`.
- [disk.rs:memory_rows] `memory_rows(root) -> Result<Vec<MemoryRow>, DiskError>`.
- [disk.rs:map_notes] `map_notes(root, change) -> Result<(), DiskError>`.
- [disk.rs:retain_notes] `retain_notes(root, keep) -> Result<(), DiskError>`.
- [disk.rs:write_memory_row] `write_memory_row(root, row) -> Result<(), DiskError>`.
- [disk.rs:write_due_times] `write_due_times(root, updates) -> Result<(), DiskError>`. A skipped row is still `Ok`.
- [disk.rs:export_apkg] `export_apkg(root) -> Result<Vec<u8>, DiskError>`.

- [format.rs:FormatError] variants `EmptyCorrect`, `UnknownChoiceId`, `EmptyGuid`, `MissingField`, `MissingDeck`, `MissingNoteType`, `BadChoices`, `BadSeparator`, `BadColumn`, `Utf8`, `NoCollection`, `Zip`, `Zstd`, `Sqlite`, `Io`.
- [format.rs:accept_text] `accept_text(text) -> Result<TextFile, FormatError>`. A missing guid is `None` on a parsed row. `html: true` still strips tags.
- [format.rs:accept_apkg] `accept_apkg(bytes) -> Result<Import, FormatError>`.
- [format.rs:accept_path] `accept_path(path) -> Result<Import, FormatError>`.

- [memory.rs:Grade] variants `Again`, `Hard`, `Good`, `Easy`.
- [memory.rs:Scheduled] public fields `memory`, `due_unix`, `log`.
- [memory.rs:schedule] `schedule(previous, elapsed_days, grade, now_unix) -> Result<Scheduled, fsrs::FSRSError>`.
- [memory.rs:grade_choice] `grade_choice(selected, correct) -> Grade`.

- [merge.rs:Library] `Library::new`, `insert`, `due`, `note`, `notes`.
- [merge.rs:ApplyReport] public fields `added`, `retired`, `changed`.
- [merge.rs:apply_text] `apply_text(library, text) -> Result<ApplyReport, FormatError>`.
- [merge.rs:apply_apkg] `apply_apkg(library, bytes) -> Result<ApplyReport, FormatError>`.

- [model.rs:Guid] `Guid::new -> Option<Guid>`, `Guid::as_str`.
- [model.rs:DeckName] `DeckName::new -> Option<DeckName>`, `DeckName::as_str`.
- [model.rs:ChoiceId] `ChoiceId::new -> Option<ChoiceId>`, `ChoiceId::as_str`.
- [model.rs:Choice] public fields `id`, `text`.
- [model.rs:NoteBody] variants `Basic`, `Reversed`, `Cloze`, `Choice`; [model.rs:NoteBody::study_cards] returns `u32`.
- [model.rs:Note] public fields `guid`, `deck`, `body`.
- [model.rs:Import] public fields `notes`, `skipped`, `scheduling_rows`.

- [desk.rs:Desk] `Desk::absent`, `phase`, `shell`, `drag_id`, `take_shell`.
- [desk.rs:Phase] variants `Absent`, `Opening(Id)`, `Shown(Id)`, `Hidden`.
- [desk.rs:DeskInput] variants `ShellReady`, `WindowOpened`, `Background`, `Foreground`, `Close`, `ShellSeen`, `Reserved`.
- [desk.rs:DeskEffect] variants `OpenWindow`, `CloseWindow`, `RemoveShell`, `Exit`, `Refuse`.
- [desk.rs:step] `step(desk, input, tray_ready) -> (Desk, Vec<DeskEffect>)`.

- [editor.rs:Place] variants `Libraries`, `Inside(Focus)`, `Settings`.
- [editor.rs:Focus] variants `Library`, `Deck(String)`, `Notes`.
- [editor.rs:Pending] variants `Root(String)`, `Deck(String)`.
- [editor.rs:Hours] variants `Inherit` and `Override`, each with `start`, `end`, `gap`; [editor.rs:Hours::start], [editor.rs:Hours::end], [editor.rs:Hours::gap], [editor.rs:Hours::own].
- [editor.rs:Step] variants `Start`, `End`, `Gap`.
- [editor.rs:Follow] variants `Stay`, `Reload`, `ReloadAndClose`.
- [editor.rs:Editor] `load`, `catalog`, `place`, `name`, `hours`, `pending`, `status`, `selected`, `set_status`, `clear_status`, `open_saved`, `new_root`, `open_root`, `new_deck`, `edit_deck`, `libraries`, `settings`, `notes`, `set_name`, `show_inherit`, `show_override`, `nudge`, `save_page`, `offer_files`, `confirm_import`, `cancel_import`, `export`, `ask_delete`, `cancel_delete`, `confirm_delete`.

- [host.rs:LIBRARY] `(960, 680)`. [host.rs:CARD] `(460, 360)`. [host.rs:MARGIN] `16`.
- [host.rs:Host] `Layer` under `cfg(target_os = "linux")`, and `Window(Seat)`.
- [host.rs:Seat] variants `LibraryCorner`, `ScreenPanel`.
- [host.rs:Force] `Layer` under `cfg(target_os = "linux")`, and `Window`.
- [host.rs:Facts] public fields `forced`, `wayland`, `layer_shell`.
- [host.rs:Side] variants `Start`, `End`.
- [host.rs:force_from] `force_from(value) -> Option<Force>`.
- [host.rs:choose] `choose(facts) -> Host`.
- [host.rs:corner_origin] `corner_origin(corner, monitor) -> (i32, i32)`.
- [host.rs:corner_align] `corner_align(corner) -> (Side, Side)`.
- [host.rs:detect] `detect() -> Facts`.
- [host.rs:layer_shell_probe] `layer_shell_probe() -> Option<bool>`.

- [library.rs:DeliveryChoice] variants `Inherit` and `Override { start, end, gap }`.
- [library.rs:DeckRow] public fields `name`, `delivery`.
- [library.rs:RootRules] public fields `start`, `end`, `gap`, `gap_seconds`.
- [library.rs:Error] variants `BadWindow`, `MissingRoot`, `MissingDeck`, `BadFileName`, `Failed`, `Exists`.
- [library.rs:Catalog] `load`, `open_id`, `root_ids`, `decks`, `create_root`, `open`, `create_deck`, `set_inherit`, `set_override`, `plan_import`, `commit_import`, `rename_root`, `delete_root`, `root_rules`, `set_root_rules`, `rename_deck`, `delete_deck`, `export_notes`.

- [markdown.rs:Block] variants `Heading { level, text }`, `Paragraph`, `Item`.
- [markdown.rs:Mark] variants `Plain`, `Strong`, `Em`.
- [markdown.rs:marks] `marks(source) -> Vec<Mark>`.
- [markdown.rs:blocks] `blocks(source) -> Vec<Block>`.

- [review.rs:Corner] variants `TopLeft`, `TopRight`, `BottomLeft`, `BottomRight`; [review.rs:Corner::label].
- [review.rs:Card] variants `Prompt`, `Answer`, `Choice`.
- [review.rs:Tick] variants `Wait`, `Open(Card)`, `Hold(Card)`.
- [review.rs:Save] variants `Done`, `MemoryOnly`, `Held`.
- [review.rs:Review] `new`, `choose_root`, `load`, `tick`, `on_tick`, `reveal`, `toggle`, `grade`, `commit`, `dismiss`, `corner`, `set_corner`, `card`, `pause`, `resume`, `review_now`, `show_tomorrow`. `on_tick` returns close, leave, or show. A queue grade does not write `shown.json`. The sitting writes it once, through `arm_gaps`, when the queue ends.

- [session.rs:Unix] `Unix::new`, `Unix::get`.
- [session.rs:Gap] `Gap::from_seconds -> Option<Gap>`, `Gap::seconds`.
- [session.rs:Minute] `Minute::new -> Option<Minute>`, `Minute::get`.
- [session.rs:Window] `Window::new -> Option<Window>`, `Window::contains`.
- [session.rs:Guid] `Guid::new -> Option<Guid>`, `Guid::as_str`.
- [session.rs:CardOrd] `CardOrd::new -> Option<CardOrd>`, `CardOrd::get`.
- [session.rs:DeckName] `DeckName::new -> Option<DeckName>`, `DeckName::as_str`.
- [session.rs:Card] `Card::new(guid, ord, due_unix)`.
- [session.rs:Deck] `Deck::new(...) -> Option<Deck>`.
- [session.rs:Session] `Session::new -> Option<Session>`, `pick`, `answer`, `set_due_unix`, `arm_gaps`, `next_allowed`, `due_unix`, `last_grade`. `answer` takes `move_gap`. A queue grade passes `false` and does not change `next_allowed`.
- [session.rs:Picked] public fields `deck`, `guid`, `ord`, `due_unix`.
- [session.rs:Review] public fields `grade`, `now`, `due_unix`.

- [tray.rs:TrayEvent] variants `Open`, `Quit`, `Pause`, `Resume`, `ReviewNow`, `ShowTomorrow`.
- [tray.rs:Face] variants `Running`, `Paused`, `Asking { count, library }`.
- [tray.rs:TrayHandle] `TrayHandle::start`, `TrayHandle::ready`, `TrayHandle::set_face`. `status()` stays `Active`. A missing `pause.json` leaves the library running. An unreadable one does not fail the library load; Resume deletes it.
- [tray.rs:subscription] `subscription() -> Subscription<TrayEvent>`.

## Invariants

- [delivery.rs:Window::new] returns `None` when `start >= end` or `end > 24 * 60`.
- [delivery.rs:Gap::new] returns `None` when `minutes < 1`.
- [model.rs:Guid::new] returns `None` when the string is empty. [model.rs:DeckName::new] and [model.rs:ChoiceId::new] do the same.
- [model.rs:NoteBody::study_cards] returns `2` for `Reversed` and `1` for `Basic`, `Cloze`, and `Choice`.
- [memory.rs:schedule] A first review has no memory state and is due after 600 seconds for Again, 21600 for Hard, 86400 for Good, and 345600 for Easy. A later review calls `fsrs::FSRS::default().next_states_with_elapsed_days` at desired retention `0.90` with the elapsed days passed to `schedule`. Ratings are `Again` 1, `Hard` 2, `Good` 3, `Easy` 4. `due_unix` is `now_unix` plus that wait. A later wait is `(interval_days as f64 * 86400.0).round().max(1.0) as i64`. The review log `delta_t` is those elapsed days.
- [memory.rs:grade_choice] returns `Grade::Good` only when every selected id is in `correct` and every correct id is in `selected`; otherwise `Grade::Again`.
- [merge.rs:apply_text] returns `Err` when `accept_text` fails. [merge.rs:apply_apkg] returns `Err` when `accept_apkg` fails.
- [format.rs:accept_text] returns `Err(EmptyGuid)` when a required guid is empty or rejected, `Err(MissingNoteType)` for an empty notetype, `Err(MissingDeck)` when the deck name is rejected, and skips a row whose notetype is not `Basic`, `Basic (and reversed card)`, `Cloze`, or `Choice`. Header checks return `Err(BadSeparator)` unless the separator is tab or comma, and `Err(BadColumn)` when a column header is not a positive 1-based index. A body returns `Err(MissingField)`, `Err(BadChoices)`, `Err(EmptyCorrect)`, or `Err(UnknownChoiceId)` when those checks fail. `scheduling_rows` on the text import is `0`.
- [format.rs:accept_apkg] returns `Err(Zip)`, `Err(Zstd)`, `Err(Io)`, or `Err(NoCollection)` when the archive has no usable collection, and `Err(Sqlite)` when a query fails. A note body uses the same missing-field and choice errors as text import.
- [format.rs:accept_path] returns `Err(Io)` when the read fails and `Err(Utf8)` when a non-`.apkg` file is not UTF-8.
- [disk.rs:open_root] returns `Err(DiskError::RootId)` when `root_id` is empty or contains `/` or `..`.
- [disk.rs:import_text] returns `Err(DiskError::RootHeader)` when [disk.rs:names_root] finds a leading `#` line, before the first non-comment line, that contains `#root:`.
- [disk.rs:parse_decks] returns `Err(DiskError::Json("missing deck name"))` when a deck name is missing or empty, and `Err(DiskError::Json("bad deck delivery"))` unless delivery is the text `inherit` or an object with `start`, `end`, and `gap`.
- [session.rs:Gap::from_seconds] returns `None` when `seconds < 0`.
- [session.rs:Minute::new] returns `None` unless `minute >= 0` and `minute < 24 * 60`.
- [session.rs:Window::new] returns `None` when `start < 0` or `start >= end` or `end > 24 * 60`.
- [session.rs:Guid::new] and [session.rs:DeckName::new] return `None` when the string is empty. [session.rs:CardOrd::new] returns `None` when `value < 0`.
- [session.rs:Deck::new] returns `None` unless every card has a distinct `(guid, ord)`.
- [session.rs:Session::new] returns `None` unless every deck name is distinct.
- [session.rs:Session::answer] returns `false` when the deck or the `(guid, ord)` card is absent. `move_gap` false leaves `next_allowed` unchanged. [session.rs:Session::set_due_unix] changes only `due_unix`. [session.rs:Session::arm_gaps] sets `next_allowed` with `saturating_add` for each named deck.
- [host.rs:force_from] returns `Some` only for exact `"window"`, and under `cfg(target_os = "linux")` exact `"layer"`. Every other string and `None` return `None`.
- [host.rs:detect] sets `wayland` only when `WAYLAND_DISPLAY` is present and non-empty.
- [host.rs:choose] selects a window seat for `Force::Window`. `Host::Layer` is returned only under `cfg(target_os = "linux")` when `forced` is `Force::Layer` or both `wayland` and `layer_shell` are true. A Wayland window uses `Seat::LibraryCorner`; a non-Wayland window uses `Seat::ScreenPanel`.
- [library.rs:Catalog::open] returns `Error::MissingRoot` when `id` is not already in `roots`.
- [library.rs:Catalog::plan_import] reads full paths for `.apkg`, `.csv`, `.txt`, and `.tsv`. One confirm publishes `collection.anki21` and `decks.json` together. A batch over 32 MiB, a package collection over 64 MiB, or a library that would pass 20,000 notes is refused before that publish.
- [library.rs:Catalog::set_override] returns `Error::BadWindow` unless `start`, `end`, and `gap` each fit in `i32` and both `retention_popup::Window::new` and `retention_popup::Gap::new` are `Some`, and returns `Error::MissingDeck` when the deck is absent.
- [library.rs:checked_window] applies that same window and gap check for [library.rs:Catalog::set_root_rules]. `set_root_rules` writes only `start`, `end`, and `gap`, so an existing `gap_seconds` is kept. If `root.json` cannot be read, the values before that check are start `540`, end `1080`, gap `45`, and `gap_seconds` `None`.
- [library.rs:Catalog::rename_root] returns `Error::BadFileName` when the trimmed destination is empty or contains `/` or `..`, `Error::Exists` when that id is already in `roots`, and `Error::MissingRoot` when `from` is not in `roots`.
- [library.rs:Catalog::rename_deck] returns `Error::BadFileName` when the trimmed destination is empty or contains `\n` or `\t`, `Error::Exists` when that name is already a deck, and `Error::MissingDeck` when `from` is not a deck.
- [library.rs:Catalog::create_deck], [library.rs:Catalog::set_inherit], [library.rs:Catalog::set_override], [library.rs:Catalog::root_rules], [library.rs:Catalog::set_root_rules], [library.rs:Catalog::rename_deck], [library.rs:Catalog::delete_deck], and [library.rs:Catalog::export_notes] return `Error::MissingRoot` when no root is open. `plan_import` returns "Choose a library first." in that case.
- [library.rs:Catalog::set_inherit] and [library.rs:Catalog::delete_deck] return `Error::MissingDeck` when the named deck is absent. [library.rs:Catalog::delete_root] returns `Error::MissingRoot` when `id` is not in `roots`.
- The Notes page asks the desktop file portal for one or more `.apkg`, `.csv`, `.txt`, and `.tsv` files. Never-shown cards share one library cap per local day, stored as the day and the count in `new_today.json`. Export stays `data_dir/exports/{open root id}.txt`.
- [library.rs:fresh_root_id] is the first `r{n}`, `n` starting at 1, that is not already in `roots`. [library.rs:fresh_deck_name] is `Deck` when `n` is 1 and `Deck {n}` otherwise, the first of those not already used.
- [markdown.rs:blocks] recognizes a heading only for 1 to 3 leading `#` followed by a space. Empty heading text and empty item text are omitted.
- [markdown.rs:marks] matches an italic `*` only when neither neighbor byte is `*`. An empty span between a marker pair is omitted. A marker without a closing pair stays plain text.
- [editor.rs:Editor::nudge] steps start and end by 30 inside `0..=1440` and gap by 5 inside `1..=1440`, via [editor.rs:slide].
- [editor.rs:Editor::edit_deck] returns immediately when no catalog deck has that name.
- [editor.rs:Editor::save_page] returns `Follow::Stay` when the page is not a library or deck, the open library id or selected deck is missing, or a catalog save or rename does not reload.
- [editor.rs:Editor::confirm_delete] returns `Follow::Stay` when `pending` is empty.
- [review.rs:Review::new] starts at `Corner::TopRight` with no session and no open card.
- [review.rs:Review::choose_root] returns a non-empty requested id unchanged. Otherwise it returns the only directory name under `data_dir/roots`, or `None` when that directory cannot be read or the count is not 1.
- [review.rs:Review::load] returns `false` and clears the session when loading returns `None`.
- [review.rs:Review::tick] returns `Tick::Hold` when a card is already open. It returns `Tick::Wait` when `local_minute` returns `None`, no session is loaded, no card is picked, or the picked face is missing.
- [review.rs:Review::reveal] returns `None` when no card is open or the open body is `Choice`.
- [review.rs:Review::toggle] returns `None` when no card is open or the open body is not `Choice`.
- [review.rs:Review::grade] returns `Save::Held` when no card is open, and returns `Save::Held` when a card is open, it is not memory-only, and no session is loaded.
- [review.rs:Review::commit] returns `Save::Held` when no card is open or the open body is not `Choice`.
- [main.rs:main] exits with status 0 and does not start the daemon when [main.rs:claim_process] returns `None`.
- [main.rs:pid_busy] returns true only when the recorded pid is `Some`, differs from `self_pid`, and `alive(pid)` is true.
- [main.rs:parse_pid] returns `None` when the trimmed text does not parse as `u32`.
- [main.rs:parse_offset] returns `None` unless the text has length 5, starts with `+` or `-`, hours and minutes parse as `i64`, and minutes are below 60.
- [main.rs:pid_path] uses `/tmp/retention-popup.pid` when `XDG_RUNTIME_DIR` is unset or empty.
- [main.rs:data_dir] returns `None` when `XDG_DATA_HOME` is unset or empty and `HOME` is unset or empty.
- [main.rs:startup_offset] returns `0` when `date +%z` fails, stdout is not UTF-8, or `parse_offset` returns `None`.
- [main.rs:unix_now] returns `0` when the clock is before the Unix epoch and `i64::MAX` when the second count does not fit in `i64`.
- [main.rs:clock] clamps minutes to `0..=1440`.
- [main.rs:listen] returns `None` for every event other than window `Opened` and window `CloseRequested`.
- [main.rs:PidFile::drop] removes the pid file only when its trimmed contents equal this process id.
- [main.rs:ensure_popup] does not open a popup when `popup_id` is already `Some`.
- [main.rs:reload_study] returns without loading when `data` is `None`, and loads an empty id when the catalog has no open id.

## Side Effects

- [delivery.rs:per_deck_shows] passes `cards` to `shows_at`, which decrements `learning_left` and rewrites `due_minute` on the chosen card.
- [merge.rs:Library::insert] pushes the note and, when a due string is given, stores it in the library map. [merge.rs:apply_text] also removes due entries for guids listed by `reset_guids`. [session.rs:Session::answer] writes the review onto the matching card and, when `move_gap` is true, advances that deck's `next_allowed`.
- [disk.rs:open_root] creates `data_dir/roots/<root_id>` and writes `root.json` when that marker is absent.
- [disk.rs:atomic_write] writes `<name>.tmp` and renames it onto `<name>`. [disk.rs:store_notes] uses it for `collection.anki21`. [disk.rs:ensure_memory] uses it for `memory.sqlite` when that file is not already present. [disk.rs:write_memory_row] reads current rows, serializes them, and atomically rewrites `memory.sqlite`. [disk.rs:write_due_times] changes `due_unix` only when the stored due still equals `captured_due`, and does not insert a row.
- [disk.rs:ensure_decks] writes `decks.json` when the file is not present or a deck name was added.
- [disk.rs:load_notes] reads `collection.anki21` when it is a file. [disk.rs:import_text] and [disk.rs:import_apkg] call [disk.rs:commit], which loads that collection, atomically rewrites it, updates `decks.json`, and may create `memory.sqlite`.
- [disk.rs:export_text] loads notes from `collection.anki21`. [disk.rs:export_apkg] reads `collection.anki21` when it is a file, otherwise builds an empty sqlite, and returns an in-memory zip whose entry is `collection.anki21` via [disk.rs:zip_sqlite].
- [disk.rs:notes_sqlite] and [disk.rs:memory_sqlite] build sqlite bytes in memory. [disk.rs:parse_decks] opens an in-memory rusqlite connection and queries `json_each`.
- [format.rs:accept_path] reads the path with `fs::read`. [format.rs:accept_apkg] reads a zip archive, zstd-decodes `collection.anki21b` when that is the entry used, and queries models, decks, cards, and notes through an in-memory rusqlite connection.
- [library.rs:Catalog::load] reads directory names under `data_dir/roots`. Startup does not read an inbox.
- [library.rs:Catalog::create_root] calls `retention_popup::open_root`, re-reads `data_dir/roots`, then opens `roots/{id}/decks.json`.
- [library.rs:Catalog::open] reads `roots/{id}/decks.json`. [library.rs:Catalog::root_rules] reads `roots/{id}/root.json` and runs `json_extract` on an in-memory connection.
- [library.rs:atomic_write] creates the directory, writes a `.tmp` file, and renames it into place. [library.rs:Catalog::create_deck], [library.rs:Catalog::set_inherit], [library.rs:Catalog::set_override], [library.rs:Catalog::rename_deck], and [library.rs:Catalog::delete_deck] use it for `decks.json`. [library.rs:Catalog::set_root_rules] uses it for `root.json`. [library.rs:Catalog::export_notes] uses it for `data_dir/exports/{id}.txt`.
- [library.rs:Catalog::commit_import] publishes the planned notes and deck list, then re-reads `decks.json`. It does not write `memory.sqlite` or `new_today.json`.
- [library.rs:Catalog::rename_root] renames `roots/{from}` to `roots/{to}`. [library.rs:Catalog::delete_root] removes `roots/{id}` with `remove_dir_all`.
- [library.rs:Catalog::rename_deck] calls `retention_popup::open_root` and `retention_popup::map_notes`. [library.rs:Catalog::delete_deck] calls `retention_popup::open_root` and `retention_popup::retain_notes`.
- [review.rs:Review::choose_root] reads `data_dir/roots`.
- [review.rs:Review::load] calls `retention_popup::open_root`, `export_text`, and `memory_rows`, reads `root.json`, `decks.json`, and `shown.json`, and runs in-memory rusqlite JSON queries.
- [review.rs:Review::grade] calls `retention_popup::write_memory_row` and [review.rs:write_shown], which writes `shown.json.tmp` and renames it to `shown.json`. [review.rs:Review::commit] persists by calling `grade`.
- [host.rs:detect] reads `RETENTION_HOST` and `WAYLAND_DISPLAY`, and when Wayland is set calls [host.rs:layer_shell_probe].
- [host.rs:layer_shell_probe] on Linux opens a Wayland connection with `Connection::connect_to_env`, roundtrips the registry once, and records whether `zwlr_layer_shell_v1` is listed. It does not bind that global. Connect or roundtrip failure returns `None`. Off Linux it returns `None`.
- [tray.rs:TrayHandle::start] creates an unbounded channel of `TrayEvent`, a face channel, and a startup channel, and spawns an OS thread named `retention-tray`. That thread registers a ksni tray with `assume_sni_available(true).spawn()`, signals startup, then applies `set_face` with the handle's update. Activate still sends `TrayEvent::Open`. The menu sends Pause, Resume, ReviewNow, or ShowTomorrow from the current face.
- [tray.rs:subscription] runs an iced stream that takes that receiver and forwards events through an iced channel of capacity 8.
- [main.rs:claim_process] reads the pid file and writes the current process id into it. [main.rs:proc_alive] checks whether `/proc/{pid}` exists. [main.rs:PidFile::drop] reads the pid file and removes it when this process still owns it.
- [main.rs:main] calls `std::process::exit(0)` when the pid claim fails. Otherwise it runs the iced layer-shell daemon with namespace `retention-controls`, top layer, background start, dark theme, and a transparent background, then drops the pid file.
- [main.rs:App::new] reads `RETENTION_ROOT`, calls [main.rs:data_dir], [main.rs:startup_offset], and [tray.rs:TrayHandle::start]. [main.rs:data_dir] reads `XDG_DATA_HOME` or else `HOME`. [main.rs:startup_offset] spawns `date +%z` and reads its stdout. [main.rs:unix_now] reads `SystemTime::now`.
- [main.rs:subscription] subscribes to a 1-second timer, window events, the boot stream, and [tray.rs:subscription]. [main.rs:boot_stream] sends `Message::Boot` once, then waits.
- [main.rs:update] requests process exit on `Quit` and tray `Quit`, and calls `iced::window::drag` when the desk has a drag id.
- [main.rs:ensure_popup] opens a top layer-shell window of size `(460, 360)` with margin 16 and namespace `retention-card`. [main.rs:close_popup] queues removal of that window.
- [main.rs:apply_desk] opens a 960 by 680 undecorated base window, queues window removal, and can request process exit. [main.rs:opened] can queue removal of a shell window.

## Verification

- Run: `cargo test`
