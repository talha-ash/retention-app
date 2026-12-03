use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::Path;

use rusqlite::Connection;
use zip::ZipArchive;

use crate::model::{
    Choice, ChoiceId, DeckName, Guid, Import, Note, NoteBody, NoteKind, ParsedRow, TextFile,
};

/// Failure while reading a text note file or an `.apkg`. Callers match on the variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatError {
    EmptyCorrect { record: u32, guid: Option<Guid> },
    UnknownChoiceId {
        record: u32,
        guid: Option<Guid>,
        id: ChoiceId,
    },
    EmptyGuid,
    MissingField { record: u32, field: &'static str },
    MissingDeck { record: u32 },
    MissingNoteType { record: u32, guid: Option<Guid> },
    BadChoices { record: u32, guid: Option<Guid> },
    Utf8File { file: String },
    DuplicateColumn { name: String },
    BadSeparator { value: String },
    BadColumn { name: &'static str },
    Utf8,
    UnclosedQuote { record: u32 },
    NoCollection,
    Zip { message: String },
    Zstd { message: String },
    Sqlite { message: String },
    Io { message: String },
}

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FormatError::EmptyCorrect { record, guid } => match guid {
                Some(guid) => write!(f, "empty Correct on record {record} ({guid})"),
                None => write!(f, "empty Correct on record {record}"),
            },
            FormatError::UnknownChoiceId { record, guid, id } => match guid {
                Some(guid) => write!(f, "unknown choice id {id} on record {record} ({guid})"),
                None => write!(f, "unknown choice id {id} on record {record}"),
            },
            FormatError::EmptyGuid => write!(f, "empty guid"),
            FormatError::MissingField { record, field } => {
                write!(f, "missing {field} on record {record}")
            }
            FormatError::MissingDeck { record } => write!(f, "missing deck on record {record}"),
            FormatError::MissingNoteType { record, guid } => match guid {
                Some(guid) => write!(f, "missing note type on record {record} ({guid})"),
                None => write!(f, "missing note type on record {record}"),
            },
            FormatError::BadChoices { record, guid } => match guid {
                Some(guid) => write!(f, "bad Choices on record {record} ({guid})"),
                None => write!(f, "bad Choices on record {record}"),
            },
            FormatError::Utf8File { file } => write!(f, "{file} is not utf-8"),
            FormatError::DuplicateColumn { name } => {
                write!(f, "two columns are mapped to {name}")
            }
            FormatError::BadSeparator { value } => write!(f, "bad separator {value}"),
            FormatError::BadColumn { name } => write!(f, "bad {name} column"),
            FormatError::Utf8 => write!(f, "file is not utf-8"),
            FormatError::UnclosedQuote { record } => {
                write!(f, "unclosed quote on record {record}")
            }
            FormatError::NoCollection => write!(f, "apkg has no collection"),
            FormatError::Zip { message } => write!(f, "zip: {message}"),
            FormatError::Zstd { message } => write!(f, "zstd: {message}"),
            FormatError::Sqlite { message } => write!(f, "sqlite: {message}"),
            FormatError::Io { message } => write!(f, "io: {message}"),
        }
    }
}

impl std::error::Error for FormatError {}

#[derive(Clone, Copy)]
enum Kind {
    Basic,
    Reversed,
    Cloze,
    Choice,
}

fn kind_of(name: &str) -> Option<Kind> {
    match name {
        "Basic" => Some(Kind::Basic),
        "Basic (and reversed card)" => Some(Kind::Reversed),
        "Cloze" => Some(Kind::Cloze),
        "Choice" => Some(Kind::Choice),
        _ => None,
    }
}

struct Headers {
    separator: char,
    separator_set: bool,
    html: bool,
    notetype: Option<String>,
    deck: Option<String>,
    guid_column: Option<usize>,
    notetype_column: Option<usize>,
    deck_column: Option<usize>,
    tags_column: Option<usize>,
    columns: Option<Vec<String>>,
}

pub fn accept_text(text: &str) -> Result<TextFile, FormatError> {
    accept_sheet(text, None, None, false)
}

pub fn accept_sheet(
    text: &str,
    separator: Option<char>,
    columns: Option<Vec<String>>,
    row1_names: bool,
) -> Result<TextFile, FormatError> {
    let (mut headers, mut rows) = split_document(text, separator)?;
    if row1_names && !rows.is_empty() {
        let names = rows.remove(0);
        if columns.is_none() {
            headers.columns = Some(names);
        }
    }
    if let Some(columns) = columns {
        headers.columns = Some(columns);
    }
    let mut parsed = Vec::new();
    let mut skipped = 0u32;
    for (index, values) in rows.into_iter().enumerate() {
        let record = (index as u32) + 1;
        let values: Vec<&str> = values.iter().map(String::as_str).collect();
        let guid_raw = cell(&values, headers.guid_column).trim();
        let guid = if guid_raw.is_empty() {
            None
        } else {
            Some(Guid::new(guid_raw).ok_or(FormatError::EmptyGuid)?)
        };
        let notetype = resolved(&headers.notetype, headers.notetype_column, &values);
        let kind = if notetype.is_empty() {
            None
        } else {
            match kind_of(&notetype) {
                Some(kind) => Some(kind),
                None => {
                    skipped += 1;
                    continue;
                }
            }
        };
        let deck_raw = resolved(&headers.deck, headers.deck_column, &values);
        let deck = if deck_raw.is_empty() {
            None
        } else if deck_raw.contains('\n') || deck_raw.contains('\r') || deck_raw.contains('\t') {
            return Err(FormatError::MissingDeck { record });
        } else {
            DeckName::new(deck_raw)
        };
        let kind_for_fields = kind.unwrap_or(Kind::Basic);
        let field_map = text_fields(&headers, kind_for_fields, &values)?;
        let body = match kind {
            Some(kind) => Some(body_from_fields(record, guid.as_ref(), kind, &field_map)?),
            None => None,
        };
        let fields: Vec<(String, String)> = field_map.into_iter().collect();
        parsed.push(ParsedRow {
            record,
            guid,
            deck,
            kind: kind.map(note_kind),
            fields,
            body,
        });
    }
    Ok(TextFile {
        rows: parsed,
        skipped,
        separator: headers.separator,
        separator_named: headers.separator_set,
        notetype: headers.notetype.as_deref().and_then(NoteKind::parse),
        deck: headers.deck,
        columns: headers.columns,
        html: headers.html,
    })
}

pub(crate) fn body_for(
    record: u32,
    guid: Option<&Guid>,
    kind: NoteKind,
    fields: &[(String, String)],
) -> Result<NoteBody, FormatError> {
    let map: HashMap<String, String> = fields.iter().cloned().collect();
    let kind = match kind {
        NoteKind::Basic => Kind::Basic,
        NoteKind::Reversed => Kind::Reversed,
        NoteKind::Cloze => Kind::Cloze,
        NoteKind::Choice => Kind::Choice,
    };
    body_from_fields(record, guid, kind, &map)
}

fn note_kind(kind: Kind) -> NoteKind {
    match kind {
        Kind::Basic => NoteKind::Basic,
        Kind::Reversed => NoteKind::Reversed,
        Kind::Cloze => NoteKind::Cloze,
        Kind::Choice => NoteKind::Choice,
    }
}

pub fn notes_from_collection(bytes: &[u8]) -> Result<Import, FormatError> {
    read_sqlite(bytes, true)
}

pub fn accept_apkg(bytes: &[u8]) -> Result<Import, FormatError> {
    let sqlite = collection_sqlite(bytes)?;
    read_sqlite(&sqlite, false)
}

pub fn accept_path(path: &Path) -> Result<Import, FormatError> {
    let bytes = fs::read(path).map_err(|err| FormatError::Io {
        message: err.to_string(),
    })?;
    let is_apkg = path.extension().and_then(|ext| ext.to_str()) == Some("apkg");
    if is_apkg {
        accept_apkg(&bytes)
    } else {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("file");
        let text = std::str::from_utf8(&bytes).map_err(|_| FormatError::Utf8File {
            file: name.to_string(),
        })?;
        let file = accept_text(text)?;
        let mut library = crate::merge::Library::new();
        crate::merge::apply_file(&mut library, &file, &crate::merge::SheetForm::from_file(&file))
            .map_err(|err| match err {
                crate::merge::PlanError::Format(err) => err,
                other => FormatError::Io {
                    message: other.to_string(),
                },
            })?;
        Ok(Import {
            notes: library.notes().to_vec(),
            skipped: file.skipped,
            scheduling_rows: 0,
        })
    }
}

fn split_document(
    text: &str,
    separator: Option<char>,
) -> Result<(Headers, Vec<Vec<String>>), FormatError> {
    let (header_lines, data) = split_header_prefix(text);
    let header_refs: Vec<&str> = header_lines.iter().map(String::as_str).collect();
    let mut headers = parse_headers(&header_refs)?;
    if let Some(separator) = separator {
        headers.separator = separator;
        headers.separator_set = true;
    } else if !headers.separator_set {
        headers.separator = if first_record_has_tab(data) { '\t' } else { ',' };
    }
    let rows = scan_data(&data, headers.separator)?;
    Ok((headers, rows))
}

fn split_header_prefix(text: &str) -> (Vec<String>, &str) {
    let mut headers = Vec::new();
    let mut rest = text;
    loop {
        let line = rest.trim_start_matches(['\r', '\n']);
        if line.is_empty() {
            return (headers, "");
        }
        let consumed = rest.len() - line.len();
        if !line.starts_with('#') {
            return (headers, &rest[consumed..]);
        }
        let end = line.find(['\n', '\r']).unwrap_or(line.len());
        headers.push(line[..end].to_string());
        let mut next = end;
        if line.as_bytes().get(next) == Some(&b'\r') {
            next += 1;
        }
        if line.as_bytes().get(next) == Some(&b'\n') {
            next += 1;
        }
        rest = &line[next..];
        let _ = consumed;
    }
}

fn header_pair(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix('#')?;
    let (key, value) = rest.split_once(':')?;
    Some((key.trim(), value.trim()))
}

fn parse_headers(lines: &[&str]) -> Result<Headers, FormatError> {
    let mut separator = '\t';
    let mut separator_set = false;
    for line in lines {
        let Some((key, value)) = header_pair(line) else {
            continue;
        };
        if key == "separator" {
            separator_set = true;
            if value.eq_ignore_ascii_case("tab") {
                separator = '\t';
            } else if value.eq_ignore_ascii_case("comma") {
                separator = ',';
            } else {
                return Err(FormatError::BadSeparator {
                    value: value.to_string(),
                });
            }
        }
    }
    let mut headers = Headers {
        separator,
        separator_set,
        html: false,
        notetype: None,
        deck: None,
        guid_column: None,
        notetype_column: None,
        deck_column: None,
        tags_column: None,
        columns: None,
    };
    for line in lines {
        let Some((key, value)) = header_pair(line) else {
            continue;
        };
        match key {
            "separator" => {}
            "html" => headers.html = value.eq_ignore_ascii_case("true"),
            "notetype" => headers.notetype = Some(value.to_string()),
            "deck" => headers.deck = Some(value.to_string()),
            "guid column" => headers.guid_column = Some(column_index(value, "guid")?),
            "notetype column" => headers.notetype_column = Some(column_index(value, "notetype")?),
            "deck column" => headers.deck_column = Some(column_index(value, "deck")?),
            "tags column" => headers.tags_column = Some(column_index(value, "tags")?),
            "columns" => {
                if !value.is_empty() {
                    headers.columns = Some(
                        value
                            .split(separator)
                            .map(|part| part.to_string())
                            .collect(),
                    );
                }
            }
            _ => {}
        }
    }
    Ok(headers)
}

fn column_index(value: &str, name: &'static str) -> Result<usize, FormatError> {
    let parsed: usize = value.parse().map_err(|_| FormatError::BadColumn { name })?;
    if parsed == 0 {
        return Err(FormatError::BadColumn { name });
    }
    Ok(parsed - 1)
}

fn stored_field(headers: &Headers, value: &str) -> String {
    if headers.html {
        html_text(value)
    } else {
        value.to_string()
    }
}

fn assign_seq(notes: &mut [Note]) {
    for (index, note) in notes.iter_mut().enumerate() {
        if note.seq == 0 {
            note.seq = (index as u64) + 1;
        }
    }
}

/// Quoted fields may contain the separator and newlines. A quote inside a
/// quoted field is two quotes. Unquoted cells still decode `\n` and `\\`.
fn scan_data(text: &str, separator: char) -> Result<Vec<Vec<String>>, FormatError> {
    let chars: Vec<char> = text.chars().collect();
    let mut records = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\n' || chars[i] == '\r' {
            i += 1;
            continue;
        }
        let record = (records.len() as u32) + 1;
        let mut fields = Vec::new();
        let mut field = String::new();
        let mut quoted = false;
        let mut in_quotes = false;
        loop {
            if i >= chars.len() {
                if in_quotes {
                    return Err(FormatError::UnclosedQuote { record });
                }
                fields.push(finish_cell(&field, quoted));
                break;
            }
            let ch = chars[i];
            if in_quotes {
                if ch == '"' {
                    if chars.get(i + 1) == Some(&'"') {
                        field.push('"');
                        i += 2;
                        continue;
                    }
                    in_quotes = false;
                    i += 1;
                    continue;
                }
                field.push(ch);
                i += 1;
                continue;
            }
            if ch == '"' && field.is_empty() {
                quoted = true;
                in_quotes = true;
                i += 1;
                continue;
            }
            if ch == separator {
                fields.push(finish_cell(&field, quoted));
                field.clear();
                quoted = false;
                i += 1;
                continue;
            }
            if ch == '\n' || ch == '\r' {
                if ch == '\r' && chars.get(i + 1) == Some(&'\n') {
                    i += 1;
                }
                i += 1;
                fields.push(finish_cell(&field, quoted));
                break;
            }
            field.push(ch);
            i += 1;
        }
        if fields.iter().all(|cell| cell.trim().is_empty()) {
            continue;
        }
        records.push(fields);
    }
    Ok(records)
}

fn finish_cell(field: &str, quoted: bool) -> String {
    if quoted {
        field.to_string()
    } else {
        field_text(field)
    }
}

fn html_text(value: &str) -> String {
    strip_tags(&decode_entities(&replace_breaks(value)))
}

fn replace_breaks(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        if let Some(len) = break_len(after) {
            out.push('\n');
            rest = &after[len..];
        } else {
            out.push('<');
            rest = &after[1..];
        }
    }
    out.push_str(rest);
    out
}

fn break_len(value: &str) -> Option<usize> {
    let bytes = value.as_bytes();
    if bytes.first() != Some(&b'<') {
        return None;
    }
    let name = value.get(1..3)?;
    if !name.eq_ignore_ascii_case("br") {
        return None;
    }
    let mut index = 3;
    if bytes.get(index) == Some(&b' ') {
        index += 1;
    }
    if bytes.get(index) == Some(&b'/') {
        index += 1;
    }
    if bytes.get(index) == Some(&b' ') {
        index += 1;
    }
    if bytes.get(index) == Some(&b'>') {
        Some(index + 1)
    } else {
        None
    }
}

fn decode_entities(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn strip_tags(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('>') {
            rest = &after[end + 1..];
        } else {
            out.push('<');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

pub(crate) fn stable_guid(deck: &str, front: &str) -> Option<Guid> {
    let front = front.trim();
    if front.is_empty() {
        return None;
    }
    let mut hash: u64 = 14_695_981_039_346_656_037;
    for byte in deck
        .as_bytes()
        .iter()
        .copied()
        .chain(std::iter::once(0))
        .chain(front.as_bytes().iter().copied())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    Guid::new(format!("{hash:016x}"))
}

fn field_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn skipped_column(headers: &Headers, index: usize) -> bool {
    headers.guid_column == Some(index)
        || headers.notetype_column == Some(index)
        || headers.deck_column == Some(index)
        || headers.tags_column == Some(index)
}

fn cell<'a>(values: &[&'a str], index: Option<usize>) -> &'a str {
    index.and_then(|i| values.get(i)).copied().unwrap_or("")
}

/// A non-empty column cell overrides the header. An empty cell keeps the header.
fn resolved(header: &Option<String>, column: Option<usize>, values: &[&str]) -> String {
    if let Some(index) = column {
        let value = cell(values, Some(index)).trim();
        if !value.is_empty() {
            return value.to_string();
        }
    }
    header.clone().unwrap_or_default()
}

fn text_fields(
    headers: &Headers,
    kind: Kind,
    values: &[&str],
) -> Result<HashMap<String, String>, FormatError> {
    let mut map = HashMap::new();
    if let Some(columns) = &headers.columns {
        for (index, name) in columns.iter().enumerate() {
            if map.contains_key(name) {
                return Err(FormatError::DuplicateColumn { name: name.clone() });
            }
            let value = values.get(index).copied().unwrap_or("");
            map.insert(name.clone(), stored_field(headers, value));
        }
        return Ok(map);
    }
    if matches!(kind, Kind::Basic | Kind::Reversed) {
        let mut kept = Vec::new();
        for (index, value) in values.iter().enumerate() {
            if skipped_column(headers, index) {
                continue;
            }
            kept.push(*value);
        }
        if let Some(front) = kept.first() {
            map.insert("Front".to_string(), stored_field(headers, front));
        }
        if let Some(back) = kept.get(1) {
            map.insert("Back".to_string(), stored_field(headers, back));
        }
    }
    Ok(map)
}

fn first_record_has_tab(data: &str) -> bool {
    let mut quoted = false;
    let mut chars = data.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            if quoted && chars.peek() == Some(&'"') {
                chars.next();
                continue;
            }
            quoted = !quoted;
            continue;
        }
        if !quoted && (ch == '\n' || ch == '\r') {
            return false;
        }
        if !quoted && ch == '\t' {
            return true;
        }
    }
    false
}

fn body_from_fields(
    record: u32,
    guid: Option<&Guid>,
    kind: Kind,
    fields: &HashMap<String, String>,
) -> Result<NoteBody, FormatError> {
    match kind {
        Kind::Basic => Ok(NoteBody::Basic {
            front: require(fields, "Front", record)?,
            back: require(fields, "Back", record)?,
        }),
        Kind::Reversed => Ok(NoteBody::Reversed {
            front: require(fields, "Front", record)?,
            back: require(fields, "Back", record)?,
        }),
        Kind::Cloze => Ok(NoteBody::Cloze {
            text: require(fields, "Text", record)?,
        }),
        Kind::Choice => {
            let prompt = require(fields, "Prompt", record)?;
            let choices_raw = require(fields, "Choices", record)?;
            let correct_raw = require(fields, "Correct", record)?;
            let explain = require(fields, "Explain", record)?;
            let choices = parse_choices(record, guid, &choices_raw)?;
            let correct = parse_correct(record, guid, &correct_raw, &choices)?;
            Ok(NoteBody::Choice {
                prompt,
                choices,
                correct,
                explain,
            })
        }
    }
}

/// A package note type this app does not name. Prompt, Front, or Question is the
/// front. Explanation, Examples, Back, or Answer is the back. Anything else stays skipped.
fn plain_card(fields: &HashMap<String, String>) -> Option<NoteBody> {
    let prompt = named(fields, &["Prompt", "Front", "Question"])?.to_string();
    let mut back = Vec::new();
    for name in ["Explanation", "Examples", "Back", "Answer"] {
        let Some(value) = named(fields, &[name]) else {
            continue;
        };
        if value != prompt && !back.iter().any(|have: &String| have == value) {
            back.push(value.to_string());
        }
    }
    if back.is_empty() {
        return None;
    }
    let front = match named(fields, &["Topic"]).filter(|topic| *topic != prompt) {
        Some(topic) => format!("{topic}\n{prompt}"),
        None => prompt,
    };
    Some(NoteBody::Basic {
        front,
        back: back.join("\n\n"),
    })
}

fn named<'a>(fields: &'a HashMap<String, String>, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|name| {
        fields
            .get(*name)
            .map(String::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
    })
}

fn require(
    fields: &HashMap<String, String>,
    name: &'static str,
    record: u32,
) -> Result<String, FormatError> {
    fields
        .get(name)
        .cloned()
        .ok_or(FormatError::MissingField { record, field: name })
}

fn parse_choices(
    record: u32,
    guid: Option<&Guid>,
    raw: &str,
) -> Result<Vec<Choice>, FormatError> {
    let mut choices = Vec::new();
    if raw.is_empty() {
        return Ok(choices);
    }
    for item in raw.split(';') {
        if item.is_empty() {
            continue;
        }
        let Some((id, text)) = item.split_once('|') else {
            return Err(FormatError::BadChoices {
                record,
                guid: guid.cloned(),
            });
        };
        let Some(id) = ChoiceId::new(id.trim()) else {
            return Err(FormatError::BadChoices {
                record,
                guid: guid.cloned(),
            });
        };
        choices.push(Choice {
            id,
            text: text.to_string(),
        });
    }
    Ok(choices)
}

fn parse_correct(
    record: u32,
    guid: Option<&Guid>,
    raw: &str,
    choices: &[Choice],
) -> Result<Vec<ChoiceId>, FormatError> {
    let mut correct = Vec::new();
    for token in raw.split_whitespace() {
        if correct.iter().any(|id: &ChoiceId| id.as_str() == token) {
            continue;
        }
        let Some(id) = ChoiceId::new(token) else {
            return Err(FormatError::EmptyCorrect {
                record,
                guid: guid.cloned(),
            });
        };
        if !choices.iter().any(|choice| choice.id.as_str() == token) {
            return Err(FormatError::UnknownChoiceId {
                record,
                guid: guid.cloned(),
                id,
            });
        }
        correct.push(id);
    }
    if correct.is_empty() {
        return Err(FormatError::EmptyCorrect {
            record,
            guid: guid.cloned(),
        });
    }
    Ok(correct)
}

const COLLECTIONS: [&str; 3] = [
    "collection.anki21b",
    "collection.anki21",
    "collection.anki2",
];

pub(crate) const COLLECTION_LIMIT: u64 = 64 * 1024 * 1024;

/// True when the first collection entry is over 64 MiB. Does not decode it.
pub fn collection_over_limit(bytes: &[u8]) -> Result<bool, FormatError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|err| FormatError::Zip {
        message: err.to_string(),
    })?;
    entry_over_limit(&mut archive)
}

/// Same check as [`collection_over_limit`], reading the package from disk.
/// The collection entry is not loaded when its uncompressed size is over 64 MiB.
pub fn package_over_limit(path: &Path) -> Result<bool, FormatError> {
    let file = fs::File::open(path).map_err(|err| FormatError::Io {
        message: err.to_string(),
    })?;
    let mut archive = ZipArchive::new(file).map_err(|err| FormatError::Zip {
        message: err.to_string(),
    })?;
    entry_over_limit(&mut archive)
}

fn entry_over_limit<R: std::io::Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
) -> Result<bool, FormatError> {
    for name in COLLECTIONS {
        let Ok(mut file) = archive.by_name(name) else {
            continue;
        };
        if name == "collection.anki21b" {
            let mut header = [0u8; 32];
            let read = file.read(&mut header).map_err(|err| FormatError::Io {
                message: err.to_string(),
            })?;
            return match zstd_content_size(&header[..read]) {
                Some(size) => Ok(size > COLLECTION_LIMIT),
                None => Ok(true),
            };
        }
        return Ok(file.size() > COLLECTION_LIMIT);
    }
    Err(FormatError::NoCollection)
}

fn zstd_content_size(header: &[u8]) -> Option<u64> {
    if header.len() < 5 || header[0..4] != [0x28, 0xB5, 0x2F, 0xFD] {
        return None;
    }
    let descriptor = header[4];
    let fcs = descriptor >> 6;
    let single = (descriptor & 0b0010_0000) != 0;
    let dict = descriptor & 0b0000_0011;
    let mut index = 5;
    if !single {
        index += 1;
    }
    index += match dict {
        0 => 0,
        1 => 1,
        2 => 2,
        _ => 4,
    };
    if fcs == 0 && !single {
        return None;
    }
    let width = if fcs == 0 { 1 } else { 1usize << (fcs - 1) };
    if header.len() < index + width {
        return None;
    }
    let mut value = 0u64;
    for (shift, byte) in header[index..index + width].iter().enumerate() {
        value |= u64::from(*byte) << (8 * shift);
    }
    Some(if fcs == 1 { value + 256 } else { value })
}

fn collection_sqlite(bytes: &[u8]) -> Result<Vec<u8>, FormatError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(|err| FormatError::Zip {
        message: err.to_string(),
    })?;
    for name in COLLECTIONS {
        let Ok(mut file) = archive.by_name(name) else {
            continue;
        };
        let mut buf = Vec::new();
        file.read_to_end(&mut buf).map_err(|err| FormatError::Io {
            message: err.to_string(),
        })?;
        if name == "collection.anki21b" {
            return zstd::decode_all(Cursor::new(buf)).map_err(|err| FormatError::Zstd {
                message: err.to_string(),
            });
        }
        return Ok(buf);
    }
    Err(FormatError::NoCollection)
}

fn read_sqlite(bytes: &[u8], own_library: bool) -> Result<Import, FormatError> {
    let conn = open_sqlite(bytes)?;
    let models = load_models(&conn)?;
    let decks = load_decks(&conn)?;
    let scheduling_rows = count_cards(&conn)?;
    let cards = load_cards(&conn)?;
    let raw_notes = load_notes(&conn)?;
    let mut notes = Vec::new();
    let mut skipped = 0u32;
    for raw in raw_notes {
        match note_from_stored(&raw, &models, &decks, &cards, !own_library, own_library)? {
            Some(note) => notes.push(note),
            None => skipped += 1,
        }
    }
    assign_seq(&mut notes);
    Ok(Import {
        notes,
        skipped,
        scheduling_rows,
    })
}

fn open_sqlite(bytes: &[u8]) -> Result<Connection, FormatError> {
    let mut conn = Connection::open_in_memory().map_err(sqlite)?;
    conn.deserialize_read_exact(rusqlite::MAIN_DB, Cursor::new(bytes), bytes.len(), true)
        .map_err(sqlite)?;
    Ok(conn)
}

fn sqlite(err: rusqlite::Error) -> FormatError {
    FormatError::Sqlite {
        message: err.to_string(),
    }
}

struct Model {
    name: String,
    fields: Vec<(i64, String)>,
}

struct RawNote {
    id: i64,
    guid: String,
    mid: i64,
    flds: String,
    seq: Option<u64>,
}

fn load_models(conn: &Connection) -> Result<HashMap<String, Model>, FormatError> {
    let mut models = HashMap::new();
    let mut stmt = conn
        .prepare(
            "SELECT key, json_extract(value, '$.name')
             FROM json_each((SELECT models FROM col LIMIT 1))",
        )
        .map_err(sqlite)?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .map_err(sqlite)?;
    for row in rows {
        let (id, name) = row.map_err(sqlite)?;
        models.insert(
            id,
            Model {
                name: name.unwrap_or_default(),
                fields: Vec::new(),
            },
        );
    }
    drop(stmt);
    let mut stmt = conn
        .prepare(
            "SELECT m.key, json_extract(f.value, '$.name'), json_extract(f.value, '$.ord')
             FROM json_each((SELECT models FROM col LIMIT 1)) AS m
             JOIN json_each(m.value, '$.flds') AS f",
        )
        .map_err(sqlite)?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<i64>>(2)?,
            ))
        })
        .map_err(sqlite)?;
    for row in rows {
        let (id, name, ord) = row.map_err(sqlite)?;
        if let Some(model) = models.get_mut(&id) {
            model
                .fields
                .push((ord.unwrap_or(0), name.unwrap_or_default()));
        }
    }
    Ok(models)
}

fn load_decks(conn: &Connection) -> Result<HashMap<String, String>, FormatError> {
    let mut stmt = conn
        .prepare(
            "SELECT key, json_extract(value, '$.name')
             FROM json_each((SELECT decks FROM col LIMIT 1))",
        )
        .map_err(sqlite)?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .map_err(sqlite)?;
    let mut decks = HashMap::new();
    for row in rows {
        let (id, name) = row.map_err(sqlite)?;
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            decks.insert(id, name);
        }
    }
    Ok(decks)
}

fn count_cards(conn: &Connection) -> Result<u32, FormatError> {
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM cards", [], |row| row.get(0))
        .map_err(sqlite)?;
    u32::try_from(count).map_err(|_| FormatError::Sqlite {
        message: "card count does not fit in u32".to_string(),
    })
}

fn load_cards(conn: &Connection) -> Result<HashMap<i64, Vec<(i64, i64)>>, FormatError> {
    let mut stmt = conn
        .prepare("SELECT nid, did, ord FROM cards")
        .map_err(sqlite)?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(sqlite)?;
    let mut cards: HashMap<i64, Vec<(i64, i64)>> = HashMap::new();
    for row in rows {
        let (nid, did, ord) = row.map_err(sqlite)?;
        cards.entry(nid).or_default().push((did, ord));
    }
    Ok(cards)
}

fn load_notes(conn: &Connection) -> Result<Vec<RawNote>, FormatError> {
    if let Ok(notes) = load_notes_sql(conn, true) {
        return Ok(notes);
    }
    load_notes_sql(conn, false)
}

fn load_notes_sql(conn: &Connection, with_seq: bool) -> Result<Vec<RawNote>, FormatError> {
    let sql = if with_seq {
        "SELECT id, guid, mid, flds, seq FROM notes ORDER BY id"
    } else {
        "SELECT id, guid, mid, flds FROM notes ORDER BY id"
    };
    let mut stmt = conn.prepare(sql).map_err(sqlite)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(RawNote {
                id: row.get(0)?,
                guid: row.get(1)?,
                mid: row.get(2)?,
                flds: row.get(3)?,
                seq: if with_seq {
                    row.get::<_, Option<i64>>(4)?.and_then(|n| u64::try_from(n).ok())
                } else {
                    None
                },
            })
        })
        .map_err(sqlite)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(sqlite)
}

fn note_from_stored(
    raw: &RawNote,
    models: &HashMap<String, Model>,
    decks: &HashMap<String, String>,
    cards: &HashMap<i64, Vec<(i64, i64)>>,
    strip_html: bool,
    own_library: bool,
) -> Result<Option<Note>, FormatError> {
    let Some(guid) = Guid::new(raw.guid.trim()) else {
        return Err(FormatError::EmptyGuid);
    };
    let Some(model) = models.get(&raw.mid.to_string()) else {
        return Ok(None);
    };
    if model.name.is_empty() {
        return Err(FormatError::MissingNoteType {
            record: 0,
            guid: Some(guid),
        });
    }
    let deck_name = match deck_for_note(raw.id, cards, decks) {
        Some(name) => name,
        None if own_library => {
            let mut names: Vec<&str> = decks.values().map(String::as_str).collect();
            names.sort_unstable();
            let Some(name) = names.first().copied() else {
                return Ok(None);
            };
            name.to_string()
        }
        None => return Ok(None),
    };
    let Some(deck) = DeckName::new(deck_name) else {
        return Ok(None);
    };
    let mut fields = apkg_fields(&model.fields, &raw.flds)?;
    if strip_html {
        for value in fields.values_mut() {
            *value = html_text(value);
        }
    }
    let body = match kind_of(&model.name) {
        Some(kind) => body_from_fields(0, Some(&guid), kind, &fields)?,
        None => match plain_card(&fields) {
            Some(body) => body,
            None => return Ok(None),
        },
    };
    Ok(Some(Note {
        guid,
        deck,
        body,
        seq: raw.seq.unwrap_or(0),
    }))
}

/// One shared deck wins. Several decks use the lowest card `ord`.
/// A note with no cards has no deck here.
fn deck_for_note(
    nid: i64,
    cards: &HashMap<i64, Vec<(i64, i64)>>,
    decks: &HashMap<String, String>,
) -> Option<String> {
    let Some(rows) = cards.get(&nid).filter(|rows| !rows.is_empty()) else {
        return None;
    };
    let mut dids: Vec<i64> = rows.iter().map(|(did, _)| *did).collect();
    dids.sort_unstable();
    dids.dedup();
    let did = if dids.len() == 1 {
        dids[0]
    } else {
        let mut ordered = rows.clone();
        ordered.sort_by_key(|(did, ord)| (*ord, *did));
        ordered[0].0
    };
    decks.get(&did.to_string()).cloned()
}

fn apkg_fields(
    fields: &[(i64, String)],
    flds: &str,
) -> Result<HashMap<String, String>, FormatError> {
    let mut ordered = fields.to_vec();
    ordered.sort_by_key(|(ord, name)| (*ord, name.clone()));
    let parts: Vec<&str> = flds.split('\u{1f}').collect();
    let mut map = HashMap::new();
    for (index, (_, name)) in ordered.iter().enumerate() {
        if name.is_empty() {
            continue;
        }
        if map.contains_key(name) {
            return Err(FormatError::DuplicateColumn { name: name.clone() });
        }
        let value = parts.get(index).copied().unwrap_or("");
        map.insert(name.clone(), value.to_string());
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn basic_sqlite() -> Vec<u8> {
        let conn = Connection::open_in_memory().unwrap();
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
        let models = r#"{"1":{"name":"Basic","flds":[{"name":"Back","ord":1},{"name":"Front","ord":0}],"tmpls":[{"name":"Card 1","ord":0}]}}"#;
        let decks = r#"{"1":{"name":"Default"},"2":{"name":"Spanish::Verbs"}}"#;
        conn.execute(
            "INSERT INTO col (id, models, decks) VALUES (1, ?1, ?2)",
            rusqlite::params![models, decks],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO notes (id, guid, mid, flds) VALUES (1, 'abc123XYZ0', 1, ?1)",
            rusqlite::params!["hablar\u{1f}to speak"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO cards (id, nid, did, ord) VALUES (1, 1, 2, 0)",
            [],
        )
        .unwrap();
        let data = conn.serialize(rusqlite::MAIN_DB).unwrap();
        data.to_vec()
    }

    fn zip_entry(name: &str, bytes: &[u8]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
        writer.finish().unwrap().into_inner()
    }

    fn basic_text() -> TextFile {
        accept_text(include_str!("../fixtures/basic.txt")).unwrap()
    }

    fn same_note(note: &Note, row: &ParsedRow) {
        assert_eq!(Some(note.guid.clone()), row.guid);
        assert_eq!(Some(note.deck.clone()), row.deck);
        assert_eq!(Some(note.body.clone()), row.body);
    }

    #[test]
    fn basic_text_reads_the_spanish_verb() {
        let import = basic_text();
        assert_eq!(import.rows.len(), 1);
        assert_eq!(import.skipped, 0);
        let note = &import.rows[0];
        assert_eq!(note.guid.as_ref().unwrap().as_str(), "abc123XYZ0");
        assert_eq!(note.deck.as_ref().unwrap().as_str(), "Spanish::Verbs");
        match note.body.as_ref() {
            Some(NoteBody::Basic { front, back }) => {
                assert_eq!(front, "hablar");
                assert_eq!(back, "to speak");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(note.body.as_ref().unwrap().study_cards(), 1);
    }

    #[test]
    fn legacy_apkg_matches_basic_text() {
        let packed = zip_entry("collection.anki21", &basic_sqlite());
        let from_apkg = accept_apkg(&packed).unwrap();
        let from_text = basic_text();
        same_note(&from_apkg.notes[0], &from_text.rows[0]);
        assert_eq!(from_apkg.skipped, from_text.skipped);
        assert_eq!(from_apkg.scheduling_rows, 1);
    }

    #[test]
    fn zstd_collection_keeps_the_basic_guid() {
        let sqlite = basic_sqlite();
        let compressed = zstd::encode_all(
            Cursor::new(sqlite.as_slice()),
            zstd::DEFAULT_COMPRESSION_LEVEL,
        )
        .unwrap();
        let packed = zip_entry("collection.anki21b", &compressed);
        let import = accept_apkg(&packed).unwrap();
        assert_eq!(import.notes[0].guid.as_str(), "abc123XYZ0");
        same_note(&import.notes[0], &basic_text().rows[0]);
    }

    #[test]
    fn a_prompt_and_explanation_note_is_a_basic_card() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "
            CREATE TABLE col (id INTEGER PRIMARY KEY, models TEXT NOT NULL, decks TEXT NOT NULL);
            CREATE TABLE notes (id INTEGER PRIMARY KEY, guid TEXT NOT NULL, mid INTEGER NOT NULL, flds TEXT NOT NULL);
            CREATE TABLE cards (id INTEGER PRIMARY KEY, nid INTEGER NOT NULL, did INTEGER NOT NULL, ord INTEGER NOT NULL);
            ",
        )
        .unwrap();
        let models = r#"{"9":{"name":"Madinah Grammar","flds":[{"name":"Id","ord":0},{"name":"Topic","ord":1},{"name":"Prompt","ord":2},{"name":"Explanation","ord":3},{"name":"Examples","ord":4}]}}"#;
        let decks = r#"{"1":{"name":"Default"},"2":{"name":"Madinah Book 3 Grammar::Lesson 01"}}"#;
        conn.execute(
            "INSERT INTO col (id, models, decks) VALUES (1, ?1, ?2)",
            rusqlite::params![models, decks],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO notes (id, guid, mid, flds) VALUES (1, 'b3g01', 9, ?1)",
            rusqlite::params!["B3-G01-01\u{1f}The three cases\u{1f}Name the three cases\u{1f}Nominative, accusative, genitive\u{1f}al-bayt"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO cards (id, nid, did, ord) VALUES (1, 1, 2, 0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO notes (id, guid, mid, flds) VALUES (2, 'onlyid', 9, ?1)",
            rusqlite::params!["no-prompt\u{1f}\u{1f}\u{1f}\u{1f}"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO cards (id, nid, did, ord) VALUES (2, 2, 2, 0)",
            [],
        )
        .unwrap();
        let data = conn.serialize(rusqlite::MAIN_DB).unwrap();
        let packed = zip_entry("collection.anki2", &data.to_vec());
        let import = accept_apkg(&packed).unwrap();
        assert_eq!(import.notes.len(), 1);
        assert_eq!(import.skipped, 1);
        assert_eq!(import.notes[0].deck.as_str(), "Madinah Book 3 Grammar::Lesson 01");
        match &import.notes[0].body {
            NoteBody::Basic { front, back } => {
                assert_eq!(front, "The three cases\nName the three cases");
                assert_eq!(back, "Nominative, accusative, genitive\n\nal-bayt");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn unknown_notetype_is_skipped() {
        let import = accept_text(include_str!("../fixtures/unknown.txt")).unwrap();
        assert_eq!(import.skipped, 1);
        assert_eq!(import.rows.len(), 1);
        assert_eq!(import.rows[0].guid.as_ref().unwrap().as_str(), "abc123XYZ0");
        assert_eq!(import.rows[0].deck.as_ref().unwrap().as_str(), "Spanish::Verbs");
        match import.rows[0].body.as_ref() {
            Some(NoteBody::Basic { front, back }) => {
                assert_eq!(front, "hablar");
                assert_eq!(back, "to speak");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn choice_fixture_has_two_correct_ids() {
        let import = accept_text(include_str!("../fixtures/choice.txt")).unwrap();
        assert_eq!(import.rows.len(), 1);
        let note = &import.rows[0];
        assert_eq!(note.guid.as_ref().unwrap().as_str(), "gradeGuid01");
        assert_eq!(note.deck.as_ref().unwrap().as_str(), "Popup");
        match note.body.as_ref() {
            Some(NoteBody::Choice {
                prompt,
                choices,
                correct,
                explain,
            }) => {
                assert_eq!(prompt, "Which of these are FSRS grades?");
                assert_eq!(choices.len(), 4);
                assert_eq!(choices[0].id.as_str(), "again");
                assert_eq!(choices[0].text, "Again");
                assert_eq!(choices[1].id.as_str(), "hard");
                assert_eq!(choices[1].text, "Hard");
                assert_eq!(choices[2].id.as_str(), "good");
                assert_eq!(choices[2].text, "Good");
                assert_eq!(choices[3].id.as_str(), "easy");
                assert_eq!(choices[3].text, "Easy");
                assert_eq!(
                    correct.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
                    vec!["again", "good"]
                );
                assert_eq!(explain, "The crate returns one next state per grade.");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(note.body.as_ref().unwrap().study_cards(), 1);
    }

    #[test]
    fn empty_correct_is_an_error() {
        let text = "\
#separator:Tab
#notetype:Choice
#deck:Popup
#columns:Prompt\tChoices\tCorrect\tExplain\tguid
#guid column:5
Which?\tagain|Again;hard|Hard;good|Good;easy|Easy\t\tBecause.\temptyGuid01
";
        let err = accept_text(text).unwrap_err();
        match err {
            FormatError::EmptyCorrect { record, guid } => {
                assert_eq!(record, 1);
                assert_eq!(guid.unwrap().as_str(), "emptyGuid01");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn unknown_choice_id_is_an_error() {
        let text = "\
#separator:Tab
#notetype:Choice
#deck:Popup
#columns:Prompt\tChoices\tCorrect\tExplain\tguid
#guid column:5
Which?\tagain|Again;good|Good\tagain nope\tBecause.\tbadGuid0001
";
        let err = accept_text(text).unwrap_err();
        match err {
            FormatError::UnknownChoiceId { record, guid, id } => {
                assert_eq!(record, 1);
                assert_eq!(guid.unwrap().as_str(), "badGuid0001");
                assert_eq!(id.as_str(), "nope");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn reversed_model_studies_two_cards() {
        let text = "\
#separator:Tab
#notetype:Basic (and reversed card)
#deck:Spanish::Verbs
#columns:Front\tBack\tguid
#guid column:3
hablar\tto speak\trevGuid0001
";
        let import = accept_text(text).unwrap();
        let note = &import.rows[0];
        match note.body.as_ref() {
            Some(NoteBody::Reversed { front, back }) => {
                assert_eq!(front, "hablar");
                assert_eq!(back, "to speak");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(note.body.as_ref().unwrap().study_cards(), 2);
    }

    fn word_row() -> &'static str {
        "\
#separator:tab
#html:true
#notetype column:1
#deck column:2
#tags column:5
Basic\tWords\tself-conscious\tA &amp; B<br>* hi\ttag
"
    }

    #[test]
    fn a_tab_file_without_a_guid_keeps_the_word() {
        let import = accept_text(word_row()).unwrap();
        let note = &import.rows[0];
        assert!(note.guid.is_none());
        assert_eq!(note.deck.as_ref().unwrap().as_str(), "Words");
        match &note.body {
            Some(NoteBody::Basic { front, back }) => {
                assert_eq!(front, "self-conscious");
                assert_eq!(back, "A & B\n* hi");
                assert!(!back.contains("<br>"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn html_false_keeps_the_guid_and_the_back() {
        let text = "\
#separator:Tab
#html:false
#notetype:Basic
#deck:D
#columns:Front\tBack\tguid
#guid column:3
word\tA<br>B &amp; C\tkeepme
";
        let import = accept_text(text).unwrap();
        let note = &import.rows[0];
        assert_eq!(note.guid.as_ref().unwrap().as_str(), "keepme");
        match note.body.as_ref() {
            Some(NoteBody::Basic { back, .. }) => assert_eq!(back, "A<br>B &amp; C"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn quoted_comma_and_newline_are_one_field() {
        let text = "\
#separator:Comma
#notetype:Basic
#deck:D
#columns:Front,Back
\"hello, world\",\"line1\nline2\"
";
        let import = accept_text(text).unwrap();
        match import.rows[0].body.as_ref() {
            Some(NoteBody::Basic { front, back }) => {
                assert_eq!(front, "hello, world");
                assert_eq!(back, "line1\nline2");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_unclosed_quote_names_the_record() {
        let text = "\
#separator:Comma
#notetype:Basic
#deck:D
\"open
";
        let err = accept_text(text).unwrap_err();
        assert_eq!(err, FormatError::UnclosedQuote { record: 1 });
    }

    #[test]
    fn a_missing_seq_column_is_filled_from_id_order() {
        let packed = zip_entry("collection.anki21", &basic_sqlite());
        let import = accept_apkg(&packed).unwrap();
        assert_eq!(import.notes[0].seq, 1);
    }

    #[test]
    fn a_package_note_with_no_cards_is_skipped() {
        let path = std::env::temp_dir().join(format!("retention-nocards-{}", std::process::id()));
        std::fs::write(&path, basic_sqlite()).unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.execute("DELETE FROM cards", []).unwrap();
        drop(conn);
        let packed = zip_entry("collection.anki21", &std::fs::read(&path).unwrap());
        let _ = std::fs::remove_file(&path);
        let import = accept_apkg(&packed).unwrap();
        assert!(import.notes.is_empty());
        assert_eq!(import.skipped, 1);
    }

    #[test]
    fn an_unknown_zstd_size_is_over_the_collection_limit() {
        let packed = zip_entry("collection.anki21b", &[0x28, 0xB5, 0x2F, 0xFD, 0x20]);
        assert_eq!(collection_over_limit(&packed).unwrap(), true);
    }
}
