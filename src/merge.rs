use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::Read;

use crate::accept_text;
use crate::format::{self, FormatError};
use crate::model::{DeckName, Guid, Note, NoteBody, NoteKind, TextFile};

/// Notes plus the due date the app owns. The due date is not in the text file.
pub struct Library {
    notes: Vec<Note>,
    due: BTreeMap<String, String>,
}

/// What one apply changed. `retired` stays 0 for a text file, because omission is not removal.
#[derive(Debug)]
pub struct ApplyReport {
    pub added: u32,
    pub retired: u32,
    pub changed: u32,
}

impl Library {
    pub fn new() -> Self {
        Self {
            notes: Vec::new(),
            due: BTreeMap::new(),
        }
    }

    pub fn insert(&mut self, note: Note, due: Option<&str>) {
        let guid = note.guid.as_str().to_string();
        if let Some(due) = due {
            self.due.insert(guid, due.to_string());
        }
        self.notes.push(note);
    }

    pub fn due(&self, guid: &str) -> Option<&str> {
        self.due.get(guid).map(String::as_str)
    }

    pub fn note(&self, guid: &str) -> Option<&Note> {
        self.notes.iter().find(|note| note.guid.as_str() == guid)
    }

    pub fn notes(&self) -> &[Note] {
        &self.notes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Duplicate {
    /// Match on the first field inside the note type. `same_deck` also requires the destination deck.
    Update { same_deck: bool },
    Skip,
    AddNew,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetForm {
    pub separator: Option<char>,
    pub notetype: Option<NoteKind>,
    pub deck: Option<String>,
    pub columns: Option<Vec<String>>,
    pub row1_names: bool,
    pub duplicate: Duplicate,
}

impl SheetForm {
    pub fn from_file(file: &TextFile) -> Self {
        Self {
            separator: Some(file.separator),
            notetype: file.notetype,
            deck: file.deck.clone(),
            columns: file.columns.clone(),
            row1_names: false,
            duplicate: Duplicate::Update { same_deck: false },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowEffect {
    Add { deck: String, seq: u64, record: u32 },
    Update { deck: String, seq: u64, record: u32 },
    Skip { reason: String },
    Refuse { reason: String },
    Prompt { reason: String },
}

#[derive(Debug)]
pub enum PlanError {
    Format(FormatError),
    FilesTooLarge,
    CollectionTooLarge,
    TooManyNotes,
    Refused { message: String },
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanError::Format(err) => write!(f, "{err}"),
            PlanError::FilesTooLarge => write!(f, "The selected files are larger than 32 MiB"),
            PlanError::CollectionTooLarge => {
                write!(f, "The package collection is larger than 64 MiB")
            }
            PlanError::TooManyNotes => write!(f, "The library would have more than 20,000 notes"),
            PlanError::Refused { message } => write!(f, "{message}"),
        }
    }
}

pub fn apply_text(library: &mut Library, text: &str) -> Result<ApplyReport, PlanError> {
    let file = accept_text(text).map_err(PlanError::Format)?;
    apply_file(library, &file, &SheetForm::from_file(&file))
}

pub fn apply_file(
    library: &mut Library,
    file: &TextFile,
    form: &SheetForm,
) -> Result<ApplyReport, PlanError> {
    let mut added = 0;
    let mut changed = 0;
    for effect in effects(library, file, form)? {
        match effect {
            RowEffect::Add { .. } => added += 1,
            RowEffect::Update { .. } => changed += 1,
            RowEffect::Refuse { reason } => return Err(PlanError::Refused { message: reason }),
            RowEffect::Prompt { reason } => return Err(PlanError::Refused { message: reason }),
            RowEffect::Skip { .. } => {}
        }
    }
    Ok(ApplyReport {
        added,
        retired: 0,
        changed,
    })
}

pub fn apply_notes(library: &mut Library, note: Note) -> Result<RowEffect, PlanError> {
    place_note(library, note, None)
}

pub fn apply_apkg(library: &mut Library, bytes: &[u8]) -> Result<ApplyReport, PlanError> {
    if format::collection_over_limit(bytes).map_err(PlanError::Format)? {
        return Err(PlanError::CollectionTooLarge);
    }
    let import = crate::accept_apkg(bytes).map_err(PlanError::Format)?;
    let mut added = 0;
    let mut changed = 0;
    for note in import.notes {
        match place_note(library, note, None)? {
            RowEffect::Add { .. } => added += 1,
            RowEffect::Update { .. } => changed += 1,
            RowEffect::Skip { .. } => {}
            RowEffect::Refuse { reason } | RowEffect::Prompt { reason } => {
                return Err(PlanError::Refused { message: reason });
            }
        }
    }
    Ok(ApplyReport {
        added,
        retired: 0,
        changed,
    })
}

pub fn effects(
    library: &mut Library,
    file: &TextFile,
    form: &SheetForm,
) -> Result<Vec<RowEffect>, PlanError> {
    let mut out = Vec::new();
    for row in &file.rows {
        let kind = form.notetype.or(row.kind);
        let Some(kind) = kind else {
            out.push(RowEffect::Prompt {
                reason: format!("record {} needs a note type", row.record),
            });
            continue;
        };
        let body = if row.kind == Some(kind) {
            row.body.clone()
        } else {
            match format::body_for(row.record, row.guid.as_ref(), kind, &row.fields) {
                Ok(body) => Some(body),
                Err(err) => {
                    out.push(RowEffect::Refuse {
                        reason: format!("record {}: {err}", row.record),
                    });
                    continue;
                }
            }
        };
        let deck_name = row
            .deck
            .as_ref()
            .map(|deck| deck.as_str().to_string())
            .or_else(|| form.deck.clone());
        let Some(deck_name) = deck_name else {
            out.push(RowEffect::Prompt {
                reason: format!("record {} needs a deck", row.record),
            });
            continue;
        };
        if deck_name.is_empty()
            || deck_name.contains('\n')
            || deck_name.contains('\r')
            || deck_name.contains('\t')
        {
            return Err(PlanError::Refused {
                message: format!("record {} has a deck name that cannot be stored", row.record),
            });
        }
        let Some(deck) = DeckName::new(deck_name.clone()) else {
            return Err(PlanError::Refused {
                message: format!("record {} has a deck name that cannot be stored", row.record),
            });
        };
        let Some(body) = body else {
            out.push(RowEffect::Prompt {
                reason: format!("record {} needs a note type", row.record),
            });
            continue;
        };
        let first = first_field(kind, &body);
        if first.trim().is_empty() {
            out.push(RowEffect::Skip {
                reason: format!("record {} has an empty first field", row.record),
            });
            continue;
        }
        let effect = match row.guid.clone() {
            Some(guid) => place_guid(library, guid, deck, body, first, row.record)?,
            None => place_new(library, deck, body, first, kind, form.duplicate, row.record)?,
        };
        out.push(effect);
    }
    Ok(out)
}

fn place_guid(
    library: &mut Library,
    guid: Guid,
    deck: DeckName,
    body: NoteBody,
    first: String,
    record: u32,
) -> Result<RowEffect, PlanError> {
    if let Some(other) = library.notes.iter().find(|note| {
        note.guid.as_str() != guid.as_str()
            && kind_of_body(&note.body) == kind_of_body(&body)
            && first_field(kind_of_body(&note.body), &note.body) == first
    }) {
        return Ok(RowEffect::Refuse {
            reason: format!(
                "record {record} guid {guid} and first field point at {} and {}",
                guid,
                other.guid
            ),
        });
    }
    place_note(
        library,
        Note {
            guid,
            deck,
            body,
            seq: 0,
        },
        Some(record),
    )
}

fn place_new(
    library: &mut Library,
    deck: DeckName,
    body: NoteBody,
    first: String,
    kind: NoteKind,
    duplicate: Duplicate,
    record: u32,
) -> Result<RowEffect, PlanError> {
    let matched = library.notes.iter().find(|note| {
        kind_of_body(&note.body) == kind
            && first_field(kind, &note.body) == first
            && match duplicate {
                Duplicate::Update { same_deck: true } => note.deck == deck,
                _ => true,
            }
    });
    match duplicate {
        Duplicate::Update { .. } => {
            if let Some(note) = matched {
                let guid = note.guid.clone();
                let deck = note.deck.clone();
                place_note(
                    library,
                    Note {
                        guid,
                        deck,
                        body,
                        seq: 0,
                    },
                    Some(record),
                )
            } else {
                add_fresh(library, deck, body, record)
            }
        }
        Duplicate::Skip => {
            if matched.is_some() {
                Ok(RowEffect::Skip {
                    reason: format!("record {record} matches an existing note"),
                })
            } else {
                add_fresh(library, deck, body, record)
            }
        }
        Duplicate::AddNew => add_fresh(library, deck, body, record),
    }
}

fn place_note(
    library: &mut Library,
    note: Note,
    record: Option<u32>,
) -> Result<RowEffect, PlanError> {
    if let Some(existing) = library
        .notes
        .iter_mut()
        .find(|stored| stored.guid == note.guid)
    {
        if kind_of_body(&existing.body) != kind_of_body(&note.body) {
            let reason = match record {
                Some(record) => format!(
                    "record {record} would change {} from {} to {}",
                    note.guid,
                    kind_of_body(&existing.body).name(),
                    kind_of_body(&note.body).name()
                ),
                None => format!(
                    "{} would change from {} to {}",
                    note.guid,
                    kind_of_body(&existing.body).name(),
                    kind_of_body(&note.body).name()
                ),
            };
            return Ok(RowEffect::Refuse { reason });
        }
        if existing.body == note.body {
            return Ok(RowEffect::Skip {
                reason: "already stored".to_string(),
            });
        }
        existing.body = note.body;
        return Ok(RowEffect::Update {
            deck: existing.deck.as_str().to_string(),
            seq: existing.seq,
            record: record.unwrap_or(0),
        });
    }
    add_with_guid(library, note, record.unwrap_or(0))
}

fn add_fresh(
    library: &mut Library,
    deck: DeckName,
    body: NoteBody,
    record: u32,
) -> Result<RowEffect, PlanError> {
    let guid = fresh_guid(library, &deck, &first_field(kind_of_body(&body), &body));
    add_with_guid(
        library,
        Note {
            guid,
            deck,
            body,
            seq: 0,
        },
        record,
    )
}

fn add_with_guid(library: &mut Library, mut note: Note, record: u32) -> Result<RowEffect, PlanError> {
    let next = library
        .notes
        .iter()
        .map(|stored| stored.seq)
        .max()
        .unwrap_or(0)
        + 1;
    note.seq = next;
    let deck = note.deck.as_str().to_string();
    let seq = note.seq;
    library.notes.push(note);
    Ok(RowEffect::Add { deck, seq, record })
}

fn fresh_guid(library: &Library, deck: &DeckName, first: &str) -> Guid {
    let banned = format::stable_guid(deck.as_str(), first);
    let mut used: HashSet<String> = library
        .notes
        .iter()
        .map(|note| note.guid.as_str().to_string())
        .collect();
    loop {
        let mut bytes = [0u8; 8];
        if File::open("/dev/urandom")
            .and_then(|mut file| file.read_exact(&mut bytes))
            .is_err()
        {
            bytes = (used.len() as u64)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .to_le_bytes();
        }
        let text: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        if banned.as_ref().is_some_and(|guid| guid.as_str() == text) || used.contains(&text) {
            used.insert(text);
            continue;
        }
        if let Some(guid) = Guid::new(text) {
            return guid;
        }
    }
}

fn kind_of_body(body: &NoteBody) -> NoteKind {
    match body {
        NoteBody::Basic { .. } => NoteKind::Basic,
        NoteBody::Reversed { .. } => NoteKind::Reversed,
        NoteBody::Cloze { .. } => NoteKind::Cloze,
        NoteBody::Choice { .. } => NoteKind::Choice,
    }
}

fn first_field(kind: NoteKind, body: &NoteBody) -> String {
    match (kind, body) {
        (NoteKind::Basic | NoteKind::Reversed, NoteBody::Basic { front, .. })
        | (NoteKind::Basic | NoteKind::Reversed, NoteBody::Reversed { front, .. }) => front.clone(),
        (NoteKind::Cloze, NoteBody::Cloze { text }) => text.clone(),
        (NoteKind::Choice, NoteBody::Choice { prompt, .. }) => prompt.clone(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use crate::model::NoteBody;

    #[test]
    fn rephrased_front_keeps_the_due_date() {
        let mut library = library_with_basic_due();

        let text = "\
#separator:Tab
#notetype:Basic
#deck:Spanish::Verbs
#columns:Front\tBack\tguid
#guid column:3
hablar ahora\tto speak\tabc123XYZ0
";
        let report = crate::apply_text(&mut library, text).unwrap();

        assert_eq!(library.due("abc123XYZ0"), Some("2026-11-20"));
        match library.note("abc123XYZ0").unwrap().body {
            NoteBody::Basic { ref front, .. } => assert_eq!(front, "hablar ahora"),
            ref other => panic!("{other:?}"),
        }
        assert_eq!(report.retired, 0);
    }

    #[test]
    fn omitted_note_stays_and_a_new_guid_is_added() {
        let mut library = library_with_basic_due();
        let text = "\
#separator:Tab
#notetype:Basic
#deck:Spanish::Verbs
#columns:Front\tBack\tguid
#guid column:3
comer\tto eat\tcomerGuid01
";
        let report = crate::apply_text(&mut library, text).unwrap();

        assert_eq!(library.due("abc123XYZ0"), Some("2026-11-20"));
        match library.note("abc123XYZ0").unwrap().body {
            NoteBody::Basic { ref front, .. } => assert_eq!(front, "hablar"),
            ref other => panic!("{other:?}"),
        }
        assert!(library.note("comerGuid01").is_some());
        assert_eq!(library.due("comerGuid01"), None);
        assert_eq!(report.added, 1);
        assert_eq!(report.retired, 0);
    }

    #[test]
    fn second_apply_reports_no_change() {
        let mut library = library_with_basic_due();
        let text = "\
#separator:Tab
#notetype:Basic
#deck:Spanish::Verbs
#columns:Front\tBack\tguid
#guid column:3
hablar ahora\tto speak\tabc123XYZ0
";
        crate::apply_text(&mut library, text).unwrap();
        let again = crate::apply_text(&mut library, text).unwrap();

        assert_eq!(again.added, 0);
        assert_eq!(again.retired, 0);
        assert_eq!(again.changed, 0);
        assert_eq!(library.due("abc123XYZ0"), Some("2026-11-20"));
    }

    #[test]
    fn back_edit_keeps_the_due_date() {
        let mut library = library_with_basic_due();
        let text = "\
#separator:Tab
#notetype:Basic
#deck:Spanish::Verbs
#columns:Front\tBack\tguid
#guid column:3
hablar\tto talk\tabc123XYZ0
";
        crate::apply_text(&mut library, text).unwrap();

        assert_eq!(library.due("abc123XYZ0"), Some("2026-11-20"));
        match library.note("abc123XYZ0").unwrap().body {
            NoteBody::Basic { ref back, .. } => assert_eq!(back, "to talk"),
            ref other => panic!("{other:?}"),
        }
    }

    #[test]
    fn reset_yes_clears_only_that_note() {
        let mut library = library_with_basic_due();
        crate::apply_text(
            &mut library,
            "\
#separator:Tab
#notetype:Basic
#deck:Spanish::Verbs
#columns:Front\tBack\tguid
#guid column:3
comer\tto eat\tcomerGuid01
",
        )
        .unwrap();
        library.due.insert("comerGuid01".to_string(), "2026-12-01".to_string());

        let text = "\
#separator:Tab
#notetype:Basic
#deck:Spanish::Verbs
#columns:Front\tBack\tguid\treset
#guid column:3
hablar\tto speak\tabc123XYZ0\tyes
comer\tto eat\tcomerGuid01\t
";
        crate::apply_text(&mut library, text).unwrap();
        let again = crate::apply_text(&mut library, text).unwrap();

        assert_eq!(library.due("abc123XYZ0"), Some("2026-11-20"));
        assert_eq!(library.due("comerGuid01"), Some("2026-12-01"));
        assert_eq!(again.changed, 0);
    }

    #[test]
    fn apkg_rephrase_keeps_the_due_date() {
        let mut library = library_with_basic_due();
        crate::apply_apkg(&mut library, &rephrased_apkg()).unwrap();

        assert_eq!(library.due("abc123XYZ0"), Some("2026-11-20"));
        match library.note("abc123XYZ0").unwrap().body {
            NoteBody::Basic { ref front, .. } => assert_eq!(front, "hablar ahora"),
            ref other => panic!("{other:?}"),
        }
    }

    fn rephrased_apkg() -> Vec<u8> {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "
            CREATE TABLE col (
                id INTEGER PRIMARY KEY,
                models TEXT NOT NULL,
                decks TEXT NOT NULL
            );
            CREATE TABLE notes (
                id INTEGER PRIMARY KEY,
                guid TEXT NOT NULL,
                mid INTEGER NOT NULL,
                flds TEXT NOT NULL
            );
            CREATE TABLE cards (
                id INTEGER PRIMARY KEY,
                nid INTEGER NOT NULL,
                did INTEGER NOT NULL,
                ord INTEGER NOT NULL
            );
            ",
        )
        .unwrap();
        let models = r#"{"1":{"name":"Basic","flds":[{"name":"Front","ord":0},{"name":"Back","ord":1}],"tmpls":[{"name":"Card 1","ord":0}]}}"#;
        let decks = r#"{"1":{"name":"Default"},"2":{"name":"Spanish::Verbs"}}"#;
        conn.execute(
            "INSERT INTO col (id, models, decks) VALUES (1, ?1, ?2)",
            rusqlite::params![models, decks],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO notes (id, guid, mid, flds) VALUES (1, 'abc123XYZ0', 1, ?1)",
            rusqlite::params!["hablar ahora\u{1f}to speak"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO cards (id, nid, did, ord) VALUES (1, 1, 2, 0)",
            [],
        )
        .unwrap();
        let sqlite = conn.serialize(rusqlite::MAIN_DB).unwrap().to_vec();
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        writer
            .start_file(
                "collection.anki21",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        std::io::Write::write_all(&mut writer, &sqlite).unwrap();
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn add_as_new_does_not_reuse_stable_guid() {
        let text = "\
#separator:Tab
#notetype:Basic
#deck:Words
#columns:Front\tBack
hola\tadios
";
        let file = crate::accept_text(text).unwrap();
        let mut form = super::SheetForm::from_file(&file);
        form.duplicate = super::Duplicate::AddNew;
        let mut library = crate::Library::new();
        crate::apply_file(&mut library, &file, &form).unwrap();
        let note = &library.notes()[0];
        let stable = crate::format::stable_guid("Words", "hola").unwrap();
        assert_ne!(note.guid.as_str(), stable.as_str());
        crate::apply_file(&mut library, &file, &form).unwrap();
        assert_eq!(library.notes().len(), 2);
        assert_ne!(library.notes()[0].guid, library.notes()[1].guid);
    }

    #[test]
    fn a_note_type_change_refuses_the_batch() {
        let mut library = crate::Library::new();
        crate::apply_text(&mut library, include_str!("../fixtures/basic.txt")).unwrap();
        let text = "\
#separator:Tab
#notetype:Cloze
#deck:Spanish::Verbs
#columns:Text\tguid
#guid column:2
hablar {{c1::now}}\tabc123XYZ0
";
        let file = crate::accept_text(text).unwrap();
        let err = crate::apply_file(&mut library, &file, &super::SheetForm::from_file(&file))
            .unwrap_err();
        assert!(err.to_string().contains("would change"));
        assert!(matches!(
            library.notes()[0].body,
            NoteBody::Basic { .. }
        ));
    }

    #[test]
    fn a_guid_and_first_field_that_point_at_different_notes_refuse() {
        let first = "\
#separator:Tab
#notetype:Basic
#deck:Words
#columns:Front\tBack\tguid
#guid column:3
hola\tadios\taaaaaaaaaaaaaaaa
other\tback\tbbbbbbbbbbbbbbbb
";
        let mut library = crate::Library::new();
        crate::apply_text(&mut library, first).unwrap();
        let clash = "\
#separator:Tab
#notetype:Basic
#deck:Words
#columns:Front\tBack\tguid
#guid column:3
other\tchanged\taaaaaaaaaaaaaaaa
";
        let file = crate::accept_text(clash).unwrap();
        let err = crate::apply_file(&mut library, &file, &super::SheetForm::from_file(&file))
            .unwrap_err();
        assert!(err.to_string().contains("first field"));
        assert_eq!(library.notes().len(), 2);
    }

    #[test]
    fn update_adds_when_the_first_field_matches_nothing() {
        let text = "\
#separator:Tab
#notetype:Basic
#deck:Words
#columns:Front\tBack
fresh\tback
";
        let file = crate::accept_text(text).unwrap();
        let mut library = crate::Library::new();
        let report =
            crate::apply_file(&mut library, &file, &super::SheetForm::from_file(&file)).unwrap();
        assert_eq!(report.added, 1);
        assert_eq!(library.notes().len(), 1);
    }

    fn library_with_basic_due() -> crate::Library {
        let mut library = crate::Library::new();
        crate::apply_text(&mut library, include_str!("../fixtures/basic.txt")).unwrap();
        library
            .due
            .insert("abc123XYZ0".to_string(), "2026-11-20".to_string());
        library
    }
}
