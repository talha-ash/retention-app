use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::format::FormatError;
use crate::merge::{ApplyReport, Library, apply_apkg, apply_text};
use crate::model::{Choice, ChoiceId, Note, NoteBody};
use crate::schedule::{DeckRecord, DeckSchedule, InheritedHours, hours_from_root};

const ROOT_JSON: &str = r#"{"start":540,"end":1080,"gap":45}"#;

const MEMORY_SCHEMA: &str = "
CREATE TABLE memory (
  guid TEXT NOT NULL,
  ord INTEGER NOT NULL,
  stability REAL NOT NULL,
  difficulty REAL NOT NULL,
  stability_fast REAL NOT NULL,
  due_unix INTEGER NOT NULL,
  opened_unix INTEGER NOT NULL DEFAULT 0,
  grade INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (guid, ord)
);
";

#[derive(Clone, Copy)]
struct Kind {
    id: i64,
    name: &'static str,
    fields: &'static [&'static str],
}

const KINDS: [Kind; 4] = [
    Kind {
        id: 1,
        name: "Basic",
        fields: &["Front", "Back"],
    },
    Kind {
        id: 2,
        name: "Basic (and reversed card)",
        fields: &["Front", "Back"],
    },
    Kind {
        id: 3,
        name: "Cloze",
        fields: &["Text"],
    },
    Kind {
        id: 4,
        name: "Choice",
        fields: &["Prompt", "Choices", "Correct", "Explain"],
    },
];

#[derive(Debug)]
pub enum DiskError {
    RootId,
    RootHeader,
    Io(std::io::Error),
    Format(FormatError),
    Sqlite(rusqlite::Error),
    Zip(String),
    Json(String),
}

impl std::fmt::Display for DiskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiskError::RootId => write!(f, "bad root id"),
            DiskError::RootHeader => write!(f, "text file names a root"),
            DiskError::Io(err) => write!(f, "io: {err}"),
            DiskError::Format(err) => write!(f, "{err}"),
            DiskError::Sqlite(err) => write!(f, "sqlite: {err}"),
            DiskError::Zip(message) => write!(f, "zip: {message}"),
            DiskError::Json(message) => write!(f, "json: {message}"),
        }
    }
}

impl std::error::Error for DiskError {}

pub struct Root {
    dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemoryRow {
    pub guid: String,
    pub ord: i64,
    pub stability: f32,
    pub difficulty: f32,
    pub stability_fast: f32,
    pub due_unix: i64,
    pub opened_unix: i64,
    pub grade: u8,
}

pub fn open_root(data_dir: &Path, root_id: &str) -> Result<Root, DiskError> {
    if root_id.is_empty() || root_id.contains('/') || root_id.contains("..") {
        return Err(DiskError::RootId);
    }
    let dir = data_dir.join("roots").join(root_id);
    fs::create_dir_all(&dir).map_err(DiskError::Io)?;
    let marker = dir.join("root.json");
    if !marker.exists() {
        fs::write(&marker, ROOT_JSON).map_err(DiskError::Io)?;
    }
    Ok(Root { dir })
}

pub fn import_text(root: &Root, text: &str) -> Result<ApplyReport, DiskError> {
    if names_root(text) {
        return Err(DiskError::RootHeader);
    }
    commit(root, |library| apply_text(library, text).map_err(plan_to_format))
}

pub fn import_apkg(root: &Root, bytes: &[u8]) -> Result<ApplyReport, DiskError> {
    commit(root, |library| {
        apply_apkg(library, bytes).map_err(plan_to_format)
    })
}

pub fn load_library_notes(root: &Root) -> Result<Vec<Note>, DiskError> {
    load_notes(&root.dir)
}

pub fn export_text(root: &Root) -> Result<String, DiskError> {
    Ok(render_text(&load_notes(&root.dir)?))
}

pub fn memory_rows(root: &Root) -> Result<Vec<MemoryRow>, DiskError> {
    read_memory(&root.dir)
}

pub fn map_notes(root: &Root, mut change: impl FnMut(&mut Note)) -> Result<(), DiskError> {
    let mut notes = load_notes(&root.dir)?;
    for note in &mut notes {
        change(note);
    }
    store_notes(&root.dir, &notes)
}

pub fn retain_notes(root: &Root, mut keep: impl FnMut(&Note) -> bool) -> Result<(), DiskError> {
    let mut notes = load_notes(&root.dir)?;
    notes.retain(|note| keep(note));
    store_notes(&root.dir, &notes)
}

pub fn write_memory_row(root: &Root, row: &MemoryRow) -> Result<(), DiskError> {
    let mut rows = read_memory(&root.dir)?;
    if let Some(existing) = rows
        .iter_mut()
        .find(|stored| stored.guid == row.guid && stored.ord == row.ord)
    {
        *existing = row.clone();
    } else {
        rows.push(row.clone());
    }
    atomic_write(&root.dir, "memory.sqlite", &memory_sqlite(&rows)?)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueUpdate {
    pub guid: String,
    pub ord: i64,
    pub captured_due: i64,
    pub new_due: i64,
}

pub fn write_due_times(root: &Root, updates: &[DueUpdate]) -> Result<(), DiskError> {
    let mut rows = read_memory(&root.dir)?;
    for update in updates {
        if let Some(row) = rows
            .iter_mut()
            .find(|row| row.guid == update.guid && row.ord == update.ord)
        {
            if row.due_unix == update.captured_due {
                row.due_unix = update.new_due;
            }
        }
    }
    atomic_write(&root.dir, "memory.sqlite", &memory_sqlite(&rows)?)
}

pub fn export_apkg(root: &Root) -> Result<Vec<u8>, DiskError> {
    let path = root.dir.join("collection.anki21");
    let sqlite = if path.is_file() {
        fs::read(&path).map_err(DiskError::Io)?
    } else {
        notes_sqlite(&[])?
    };
    zip_sqlite(&sqlite)
}

fn names_root(text: &str) -> bool {
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if !line.starts_with('#') {
            break;
        }
        if line.contains("#root:") {
            return true;
        }
    }
    false
}

fn plan_to_format(err: crate::merge::PlanError) -> FormatError {
    match err {
        crate::merge::PlanError::Format(err) => err,
        other => FormatError::Io {
            message: other.to_string(),
        },
    }
}

fn commit(
    root: &Root,
    apply: impl FnOnce(&mut Library) -> Result<ApplyReport, FormatError>,
) -> Result<ApplyReport, DiskError> {
    let mut library = load_library(&root.dir)?;
    let report = apply(&mut library).map_err(DiskError::Format)?;
    let decks = merged_decks(&root.dir, library.notes())?;
    publish_library(root, library.notes(), &crate::schedule::render_decks(&decks))?;
    Ok(report)
}

pub fn publish_library(root: &Root, notes: &[Note], decks_json: &str) -> Result<(), DiskError> {
    let notes_tmp = root.dir.join("collection.anki21.tmp");
    let decks_tmp = root.dir.join("decks.json.tmp");
    fs::write(&notes_tmp, notes_sqlite(notes)?).map_err(DiskError::Io)?;
    fs::write(&decks_tmp, decks_json).map_err(DiskError::Io)?;
    if let Err(err) = activate_temps(&root.dir) {
        let _ = fs::remove_file(&notes_tmp);
        let _ = fs::remove_file(&decks_tmp);
        return Err(DiskError::Io(err));
    }
    Ok(())
}

fn activate_temps(dir: &Path) -> std::io::Result<()> {
    let notes = dir.join("collection.anki21");
    let notes_tmp = dir.join("collection.anki21.tmp");
    let notes_bak = dir.join("collection.anki21.bak");
    let decks = dir.join("decks.json");
    let decks_tmp = dir.join("decks.json.tmp");
    let decks_bak = dir.join("decks.json.bak");
    if notes.is_file() {
        fs::rename(&notes, &notes_bak)?;
    }
    if let Err(err) = fs::rename(&notes_tmp, &notes) {
        if notes_bak.is_file() {
            let _ = fs::rename(&notes_bak, &notes);
        }
        return Err(err);
    }
    if decks.is_file() {
        if let Err(err) = fs::rename(&decks, &decks_bak) {
            if notes_bak.is_file() {
                let _ = fs::rename(&notes_bak, &notes);
            }
            return Err(err);
        }
    }
    if let Err(err) = fs::rename(&decks_tmp, &decks) {
        if notes_bak.is_file() {
            let _ = fs::rename(&notes_bak, &notes);
        }
        if decks_bak.is_file() {
            let _ = fs::rename(&decks_bak, &decks);
        }
        return Err(err);
    }
    let _ = fs::remove_file(&notes_bak);
    let _ = fs::remove_file(&decks_bak);
    Ok(())
}

fn merged_decks(dir: &Path, notes: &[Note]) -> Result<Vec<DeckRecord>, DiskError> {
    let path = dir.join("decks.json");
    let mut decks = if path.is_file() {
        let text = fs::read_to_string(&path).map_err(DiskError::Io)?;
        crate::schedule::parse_decks(&text, inherited_hours(dir)).map_err(DiskError::Json)?
    } else {
        Vec::new()
    };
    for name in sorted_decks(notes) {
        if name.is_empty() || name.contains('\n') || name.contains('\r') || name.contains('\t') {
            return Err(DiskError::Json(format!("bad deck name {name}")));
        }
        if decks.iter().any(|deck| deck.name == name) {
            continue;
        }
        decks.push(DeckRecord {
            name,
            schedule: DeckSchedule::stopped(),
        });
    }
    Ok(decks)
}

fn inherited_hours(dir: &Path) -> InheritedHours {
    match fs::read_to_string(dir.join("root.json")) {
        Ok(text) => hours_from_root(&text),
        Err(_) => InheritedHours::stock(),
    }
}

fn load_library(dir: &Path) -> Result<Library, DiskError> {
    let mut library = Library::new();
    for note in load_notes(dir)? {
        library.insert(note, None);
    }
    Ok(library)
}

fn load_notes(dir: &Path) -> Result<Vec<Note>, DiskError> {
    let path = dir.join("collection.anki21");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let sqlite = fs::read(&path).map_err(DiskError::Io)?;
    let import = crate::format::notes_from_collection(&sqlite).map_err(DiskError::Format)?;
    Ok(import.notes)
}

fn store_notes(dir: &Path, notes: &[Note]) -> Result<(), DiskError> {
    atomic_write(dir, "collection.anki21", &notes_sqlite(notes)?)
}

fn atomic_write(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), DiskError> {
    let tmp = dir.join(format!("{name}.tmp"));
    fs::write(&tmp, bytes).map_err(DiskError::Io)?;
    fs::rename(&tmp, dir.join(name)).map_err(DiskError::Io)?;
    Ok(())
}

fn zip_sqlite(sqlite: &[u8]) -> Result<Vec<u8>, DiskError> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file("collection.anki21", SimpleFileOptions::default())
        .map_err(|err| DiskError::Zip(err.to_string()))?;
    writer.write_all(sqlite).map_err(DiskError::Io)?;
    Ok(writer
        .finish()
        .map_err(|err| DiskError::Zip(err.to_string()))?
        .into_inner())
}

fn kind_of(body: &NoteBody) -> Kind {
    match body {
        NoteBody::Basic { .. } => KINDS[0],
        NoteBody::Reversed { .. } => KINDS[1],
        NoteBody::Cloze { .. } => KINDS[2],
        NoteBody::Choice { .. } => KINDS[3],
    }
}

fn notes_sqlite(notes: &[Note]) -> Result<Vec<u8>, DiskError> {
    let conn = Connection::open_in_memory().map_err(DiskError::Sqlite)?;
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
            flds TEXT NOT NULL,
            seq INTEGER NOT NULL
        );
        CREATE TABLE cards (
            id INTEGER PRIMARY KEY,
            nid INTEGER NOT NULL,
            did INTEGER NOT NULL,
            ord INTEGER NOT NULL
        );
        ",
    )
    .map_err(DiskError::Sqlite)?;

    let mut ordered = notes.to_vec();
    ordered.sort_by(|left, right| left.guid.as_str().cmp(right.guid.as_str()));
    let deck_names = sorted_decks(&ordered);
    conn.execute(
        "INSERT INTO col (id, models, decks) VALUES (1, ?1, ?2)",
        params![models_json(&ordered), decks_object(&deck_names)],
    )
    .map_err(DiskError::Sqlite)?;

    let mut card_id = 1i64;
    for (index, note) in ordered.iter().enumerate() {
        let nid = (index as i64) + 1;
        let did = deck_id(&deck_names, note.deck.as_str());
        conn.execute(
            "INSERT INTO notes (id, guid, mid, flds, seq) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                nid,
                note.guid.as_str(),
                kind_of(&note.body).id,
                flds_of(&note.body),
                note.seq
            ],
        )
        .map_err(DiskError::Sqlite)?;
        let cards = i64::from(note.body.study_cards());
        for ord in 0..cards {
            conn.execute(
                "INSERT INTO cards (id, nid, did, ord) VALUES (?1, ?2, ?3, ?4)",
                params![card_id, nid, did, ord],
            )
            .map_err(DiskError::Sqlite)?;
            card_id += 1;
        }
    }

    let data = conn
        .serialize(rusqlite::MAIN_DB)
        .map_err(DiskError::Sqlite)?;
    Ok(data.to_vec())
}

fn sorted_decks(notes: &[Note]) -> Vec<String> {
    let mut names: Vec<String> = notes
        .iter()
        .map(|note| note.deck.as_str().to_string())
        .collect();
    names.sort();
    names.dedup();
    names
}

fn deck_id(names: &[String], deck: &str) -> i64 {
    names
        .iter()
        .position(|name| name == deck)
        .map(|index| (index as i64) + 1)
        .unwrap_or(1)
}

fn models_json(notes: &[Note]) -> String {
    let mut kinds = Vec::new();
    for note in notes {
        let kind = kind_of(&note.body);
        if kinds.iter().any(|stored: &Kind| stored.id == kind.id) {
            continue;
        }
        kinds.push(kind);
    }
    kinds.sort_by_key(|kind| kind.id);
    let parts: Vec<String> = kinds
        .iter()
        .map(|kind| {
            format!(
                r#""{}":{{"name":"{}","flds":{}}}"#,
                kind.id,
                kind.name,
                fields_json(kind.fields)
            )
        })
        .collect();
    format!("{{{}}}", parts.join(","))
}

fn fields_json(fields: &[&str]) -> String {
    let parts: Vec<String> = fields
        .iter()
        .enumerate()
        .map(|(ord, name)| format!(r#"{{"name":"{name}","ord":{ord}}}"#))
        .collect();
    format!("[{}]", parts.join(","))
}

fn decks_object(names: &[String]) -> String {
    let parts: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(index, name)| format!(r#""{}":{{"name":"{}"}}"#, index + 1, json_escape(name)))
        .collect();
    format!("{{{}}}", parts.join(","))
}

fn flds_of(body: &NoteBody) -> String {
    match body {
        NoteBody::Basic { front, back } | NoteBody::Reversed { front, back } => {
            format!("{front}\u{1f}{back}")
        }
        NoteBody::Cloze { text } => text.clone(),
        NoteBody::Choice {
            prompt,
            choices,
            correct,
            explain,
        } => format!(
            "{prompt}\u{1f}{}\u{1f}{}\u{1f}{explain}",
            choices_field(choices),
            correct_field(correct)
        ),
    }
}

fn choices_field(choices: &[Choice]) -> String {
    choices
        .iter()
        .map(|choice| format!("{}|{}", choice.id.as_str(), choice.text))
        .collect::<Vec<_>>()
        .join(";")
}

fn correct_field(correct: &[ChoiceId]) -> String {
    correct
        .iter()
        .map(ChoiceId::as_str)
        .collect::<Vec<_>>()
        .join(" ")
}

fn read_memory(dir: &Path) -> Result<Vec<MemoryRow>, DiskError> {
    let path = dir.join("memory.sqlite");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let bytes = fs::read(&path).map_err(DiskError::Io)?;
    let mut conn = Connection::open_in_memory().map_err(DiskError::Sqlite)?;
    conn.deserialize_read_exact(
        rusqlite::MAIN_DB,
        Cursor::new(bytes.as_slice()),
        bytes.len(),
        false,
    )
    .map_err(DiskError::Sqlite)?;
    ensure_opened_column(&conn)?;
    ensure_grade_column(&conn)?;
    let mut stmt = conn
        .prepare(
            "SELECT guid, ord, stability, difficulty, stability_fast, due_unix, opened_unix, grade
             FROM memory ORDER BY guid, ord",
        )
        .map_err(DiskError::Sqlite)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(MemoryRow {
                guid: row.get(0)?,
                ord: row.get(1)?,
                stability: row.get(2)?,
                difficulty: row.get(3)?,
                stability_fast: row.get(4)?,
                due_unix: row.get(5)?,
                opened_unix: row.get(6)?,
                grade: row.get(7)?,
            })
        })
        .map_err(DiskError::Sqlite)?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(DiskError::Sqlite)
}

fn ensure_opened_column(conn: &Connection) -> Result<(), DiskError> {
    let mut stmt = conn
        .prepare("PRAGMA table_info(memory)")
        .map_err(DiskError::Sqlite)?;
    let names = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(DiskError::Sqlite)?;
    for name in names {
        if name.map_err(DiskError::Sqlite)? == "opened_unix" {
            return Ok(());
        }
    }
    conn.execute(
        "ALTER TABLE memory ADD COLUMN opened_unix INTEGER NOT NULL DEFAULT 0",
        [],
    )
    .map_err(DiskError::Sqlite)?;
    Ok(())
}

fn ensure_grade_column(conn: &Connection) -> Result<(), DiskError> {
    let mut stmt = conn
        .prepare("PRAGMA table_info(memory)")
        .map_err(DiskError::Sqlite)?;
    let names = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(DiskError::Sqlite)?;
    for name in names {
        if name.map_err(DiskError::Sqlite)? == "grade" {
            return Ok(());
        }
    }
    conn.execute(
        "ALTER TABLE memory ADD COLUMN grade INTEGER NOT NULL DEFAULT 0",
        [],
    )
    .map_err(DiskError::Sqlite)?;
    Ok(())
}

fn memory_sqlite(rows: &[MemoryRow]) -> Result<Vec<u8>, DiskError> {
    let conn = Connection::open_in_memory().map_err(DiskError::Sqlite)?;
    conn.execute_batch(MEMORY_SCHEMA)
        .map_err(DiskError::Sqlite)?;
    for row in rows {
        conn.execute(
            "INSERT INTO memory (guid, ord, stability, difficulty, stability_fast, due_unix, opened_unix, grade)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                row.guid,
                row.ord,
                row.stability,
                row.difficulty,
                row.stability_fast,
                row.due_unix,
                row.opened_unix,
                row.grade
            ],
        )
        .map_err(DiskError::Sqlite)?;
    }
    let data = conn
        .serialize(rusqlite::MAIN_DB)
        .map_err(DiskError::Sqlite)?;
    Ok(data.to_vec())
}

fn json_escape(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch.is_control() => out.push_str(&format!("\\u{:04x}", u32::from(ch))),
            ch => out.push(ch),
        }
    }
    out
}

fn render_text(notes: &[Note]) -> String {
    let mut notes = notes.to_vec();
    notes.sort_by(|left, right| left.guid.as_str().cmp(right.guid.as_str()));
    let uniform_type = notes.first().and_then(|note| {
        let name = kind_of(&note.body).name;
        notes
            .iter()
            .all(|other| kind_of(&other.body).name == name)
            .then_some(name)
    });
    let uniform_deck = notes.first().and_then(|note| {
        let deck = note.deck.as_str();
        notes
            .iter()
            .all(|other| other.deck.as_str() == deck)
            .then_some(deck)
    });
    let mut columns = if let Some(name) = uniform_type {
        KINDS
            .iter()
            .find(|kind| kind.name == name)
            .map(|kind| kind.fields.to_vec())
            .unwrap_or_default()
    } else {
        all_fields()
    };
    let notetype_column = if uniform_type.is_none() {
        columns.push("notetype");
        Some(columns.len())
    } else {
        None
    };
    let deck_column = if uniform_deck.is_none() {
        columns.push("deck");
        Some(columns.len())
    } else {
        None
    };
    columns.push("guid");
    let guid_column = columns.len();

    let mut lines = vec!["#separator:Tab".to_string(), "#html:false".to_string()];
    if let Some(name) = uniform_type {
        lines.push(format!("#notetype:{name}"));
    }
    if let Some(deck) = uniform_deck {
        lines.push(format!("#deck:{deck}"));
    }
    lines.push(format!("#columns:{}", columns.join("\t")));
    if let Some(index) = notetype_column {
        lines.push(format!("#notetype column:{index}"));
    }
    if let Some(index) = deck_column {
        lines.push(format!("#deck column:{index}"));
    }
    lines.push(format!("#guid column:{guid_column}"));
    for note in &notes {
        lines.push(note_cells(note, &columns).join("\t"));
    }
    format!("{}\n", lines.join("\n"))
}

fn all_fields() -> Vec<&'static str> {
    let mut fields = Vec::new();
    for kind in KINDS {
        for field in kind.fields {
            if !fields.contains(field) {
                fields.push(field);
            }
        }
    }
    fields
}

fn note_cells(note: &Note, columns: &[&str]) -> Vec<String> {
    columns
        .iter()
        .map(|column| match *column {
            "guid" => note.guid.as_str().to_string(),
            "deck" => note.deck.as_str().to_string(),
            "notetype" => kind_of(&note.body).name.to_string(),
            name => field_value(&note.body, name),
        })
        .collect()
}

fn escape_field(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            other => out.push(other),
        }
    }
    out
}

fn field_value(body: &NoteBody, name: &str) -> String {
    let raw = field_raw(body, name);
    escape_field(&raw)
}

fn field_raw(body: &NoteBody, name: &str) -> String {
    match (body, name) {
        (NoteBody::Basic { front, .. } | NoteBody::Reversed { front, .. }, "Front") => {
            front.clone()
        }
        (NoteBody::Basic { back, .. } | NoteBody::Reversed { back, .. }, "Back") => back.clone(),
        (NoteBody::Cloze { text }, "Text") => text.clone(),
        (NoteBody::Choice { prompt, .. }, "Prompt") => prompt.clone(),
        (NoteBody::Choice { choices, .. }, "Choices") => choices_field(choices),
        (NoteBody::Choice { correct, .. }, "Correct") => correct_field(correct),
        (NoteBody::Choice { explain, .. }, "Explain") => explain.clone(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Cursor;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::NoteBody;
    use crate::accept_apkg;

    fn notes_of(text: &str) -> Vec<crate::Note> {
        let mut library = crate::Library::new();
        crate::apply_text(&mut library, text).unwrap();
        library.notes().to_vec()
    }

    #[test]
    fn seq_survives_a_guid_sorted_rewrite() {
        let dir = temp_dir();
        let root = super::open_root(&dir, "seq").unwrap();
        let text = "\
#separator:Tab
#notetype:Basic
#deck:D
#columns:Front\tBack\tguid
#guid column:3
b\tback\tbbbbbbbbbbbbbbbb
a\tback\taaaaaaaaaaaaaaaa
";
        super::import_text(&root, text).unwrap();
        let bytes = fs::read(root.dir.join("collection.anki21")).unwrap();
        let notes = crate::format::notes_from_collection(&bytes)
            .unwrap()
            .notes;
        let a = notes
            .iter()
            .find(|note| note.guid.as_str() == "aaaaaaaaaaaaaaaa")
            .unwrap();
        let b = notes
            .iter()
            .find(|note| note.guid.as_str() == "bbbbbbbbbbbbbbbb")
            .unwrap();
        assert_eq!(b.seq, 1);
        assert_eq!(a.seq, 2);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn roundtrip_basic() {
        let dir = temp_dir();
        let root = super::open_root(&dir, "basic").unwrap();
        super::import_text(&root, include_str!("../fixtures/basic.txt")).unwrap();

        let exported = notes_of(&super::export_text(&root).unwrap());
        let fixture = notes_of(include_str!("../fixtures/basic.txt"));
        assert_eq!(exported, fixture);
        let note = &exported[0];
        assert_eq!(note.guid.as_str(), "abc123XYZ0");
        assert_eq!(note.deck.as_str(), "Spanish::Verbs");
        match &note.body {
            NoteBody::Basic { front, back } => {
                assert_eq!(front, "hablar");
                assert_eq!(back, "to speak");
            }
            other => panic!("{other:?}"),
        }

        let bytes = super::export_apkg(&root).unwrap();
        let from_apkg = accept_apkg(&bytes).unwrap();
        assert_eq!(from_apkg.notes, fixture);
        assert_eq!(zip_names(&bytes), vec!["collection.anki21".to_string()]);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_deck_rename_restores_the_note_collection() {
        let dir = temp_dir();
        let root = super::open_root(&dir, "basic").unwrap();
        super::import_text(&root, include_str!("../fixtures/basic.txt")).unwrap();
        let notes = fs::read(root.dir.join("collection.anki21")).unwrap();
        let decks = fs::read(root.dir.join("decks.json")).unwrap();
        fs::create_dir(root.dir.join("decks.json.bak")).unwrap();
        fs::write(root.dir.join("decks.json.bak").join("blocked"), b"x").unwrap();
        let err = super::publish_library(
            &root,
            &notes_of(include_str!("../fixtures/basic.txt")),
            "[]",
        );
        assert!(err.is_err());
        assert_eq!(fs::read(root.dir.join("collection.anki21")).unwrap(), notes);
        assert_eq!(fs::read(root.dir.join("decks.json")).unwrap(), decks);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn markdown_newlines_stay_on_one_row() {
        let dir = temp_dir();
        let root = super::open_root(&dir, "basic").unwrap();
        let text = "#separator:Tab\n#html:false\n#notetype:Basic\n#deck:Words\n#columns:Front\tBack\tguid\n#guid column:3\nhola\t# Greetings\\n\\n- hi\tabc123XYZ0\n";
        super::import_text(&root, text).unwrap();
        let exported = super::export_text(&root).unwrap();
        assert!(exported.contains("\\n"));
        assert!(!exported.contains("\n- hi"));
        let notes = notes_of(&exported);
        match &notes[0].body {
            NoteBody::Basic { back, .. } => assert_eq!(back, "# Greetings\n\n- hi"),
            other => panic!("{other:?}"),
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn second_import_keeps_memory_and_ignores_tmp() {
        let dir = temp_dir();
        let root = super::open_root(&dir, "basic").unwrap();
        let text = include_str!("../fixtures/basic.txt");
        super::import_text(&root, text).unwrap();
        super::write_memory_row(
            &root,
            &super::MemoryRow {
                guid: "abc123XYZ0".to_string(),
                ord: 0,
                stability: 1.0,
                difficulty: 1.0,
                stability_fast: 1.0,
                due_unix: 99,
                opened_unix: 0,
                grade: 0,
            },
        )
        .unwrap();
        super::import_text(&root, text).unwrap();
        let rows = super::memory_rows(&root).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].guid, "abc123XYZ0");
        assert_eq!(rows[0].ord, 0);
        assert_eq!(rows[0].stability, 1.0);
        assert_eq!(rows[0].difficulty, 1.0);
        assert_eq!(rows[0].stability_fast, 1.0);
        assert_eq!(rows[0].due_unix, 99);
        assert_eq!(rows[0].opened_unix, 0);

        fs::write(root.dir.join("collection.anki21.tmp"), b"garbage").unwrap();
        super::import_text(&root, text).unwrap();
        let exported = notes_of(&super::export_text(&root).unwrap());
        match &exported[0].body {
            NoteBody::Basic { front, back } => {
                assert_eq!(front, "hablar");
                assert_eq!(back, "to speak");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(super::memory_rows(&root).unwrap()[0].due_unix, 99);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn root_header_does_not_write_collection() {
        let dir = temp_dir();
        let root = super::open_root(&dir, "basic").unwrap();
        let text = "\
#root:somewhere
#separator:Tab
#html:false
#notetype:Basic
#deck:Spanish::Verbs
#columns:Front\tBack\tguid
#guid column:3
hablar\tto speak\tabc123XYZ0
";
        match super::import_text(&root, text) {
            Err(super::DiskError::RootHeader) => {}
            Err(err) => panic!("{err}"),
            Ok(_) => panic!("imported a file that names a root"),
        }
        assert!(!root.dir.join("collection.anki21").exists());

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_old_memory_file_reads_opened_unix_as_zero() {
        let dir = temp_dir();
        let root = super::open_root(&dir, "basic").unwrap();
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE memory (
              guid TEXT NOT NULL,
              ord INTEGER NOT NULL,
              stability REAL NOT NULL,
              difficulty REAL NOT NULL,
              stability_fast REAL NOT NULL,
              due_unix INTEGER NOT NULL,
              PRIMARY KEY (guid, ord)
            );",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO memory (guid, ord, stability, difficulty, stability_fast, due_unix)
             VALUES ('abc123XYZ0', 0, 1.0, 2.0, 1.0, 99)",
            [],
        )
        .unwrap();
        let data = conn.serialize(rusqlite::MAIN_DB).unwrap();
        fs::write(root.dir.join("memory.sqlite"), data.to_vec()).unwrap();
        let rows = super::memory_rows(&root).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].guid, "abc123XYZ0");
        assert_eq!(rows[0].due_unix, 99);
        assert_eq!(rows[0].opened_unix, 0);
        assert_eq!(rows[0].grade, 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_old_memory_file_reads_grade_as_zero() {
        let dir = temp_dir();
        let root = super::open_root(&dir, "basic").unwrap();
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE memory (
              guid TEXT NOT NULL,
              ord INTEGER NOT NULL,
              stability REAL NOT NULL,
              difficulty REAL NOT NULL,
              stability_fast REAL NOT NULL,
              due_unix INTEGER NOT NULL,
              opened_unix INTEGER NOT NULL DEFAULT 0,
              PRIMARY KEY (guid, ord)
            );",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO memory (guid, ord, stability, difficulty, stability_fast, due_unix, opened_unix)
             VALUES ('abc123XYZ0', 0, 1.0, 2.0, 1.0, 99, 42)",
            [],
        )
        .unwrap();
        let data = conn.serialize(rusqlite::MAIN_DB).unwrap();
        fs::write(root.dir.join("memory.sqlite"), data.to_vec()).unwrap();
        let rows = super::memory_rows(&root).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].guid, "abc123XYZ0");
        assert_eq!(rows[0].due_unix, 99);
        assert_eq!(rows[0].opened_unix, 42);
        assert_eq!(rows[0].grade, 0);
        let _ = fs::remove_dir_all(dir);
    }

    fn temp_dir() -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("retention-disk-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn zip_names(bytes: &[u8]) -> Vec<String> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        (0..archive.len())
            .map(|index| archive.by_index(index).unwrap().name().to_string())
            .collect()
    }
}
