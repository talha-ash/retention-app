/// Identity of one note. Empty strings are rejected at creation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guid(String);

impl Guid {
    pub fn new(value: impl Into<String>) -> Option<Self> {
        let value = value.into();
        if value.is_empty() {
            None
        } else {
            Some(Self(value))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Guid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Deck name, including any `::` separators Anki stores in the name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckName(String);

impl DeckName {
    pub fn new(value: impl Into<String>) -> Option<Self> {
        let value = value.into();
        if value.is_empty() {
            None
        } else {
            Some(Self(value))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for DeckName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Id of one option inside a Choice note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoiceId(String);

impl ChoiceId {
    pub fn new(value: impl Into<String>) -> Option<Self> {
        let value = value.into();
        if value.is_empty() {
            None
        } else {
            Some(Self(value))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ChoiceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub id: ChoiceId,
    pub text: String,
}

/// What a note studies. Card counts are fixed by the variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteBody {
    Basic {
        front: String,
        back: String,
    },
    Reversed {
        front: String,
        back: String,
    },
    Cloze {
        text: String,
    },
    Choice {
        prompt: String,
        choices: Vec<Choice>,
        correct: Vec<ChoiceId>,
        explain: String,
    },
}

impl NoteBody {
    pub fn study_cards(&self) -> u32 {
        match self {
            NoteBody::Reversed { .. } => 2,
            NoteBody::Basic { .. } | NoteBody::Cloze { .. } | NoteBody::Choice { .. } => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteKind {
    Basic,
    Reversed,
    Cloze,
    Choice,
}

impl NoteKind {
    pub fn name(self) -> &'static str {
        match self {
            NoteKind::Basic => "Basic",
            NoteKind::Reversed => "Basic (and reversed card)",
            NoteKind::Cloze => "Cloze",
            NoteKind::Choice => "Choice",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "Basic" => Some(NoteKind::Basic),
            "Basic (and reversed card)" => Some(NoteKind::Reversed),
            "Cloze" => Some(NoteKind::Cloze),
            "Choice" => Some(NoteKind::Choice),
            _ => None,
        }
    }
}

/// One spreadsheet record. A missing guid stays `None` until a note is added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedRow {
    pub record: u32,
    pub guid: Option<Guid>,
    pub deck: Option<DeckName>,
    pub kind: Option<NoteKind>,
    pub fields: Vec<(String, String)>,
    pub body: Option<NoteBody>,
}

/// A text file after the quote-aware read. This is not a list of stored notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFile {
    pub rows: Vec<ParsedRow>,
    pub skipped: u32,
    /// Separator the file named, or the guess when it named none.
    pub separator: char,
    pub separator_named: bool,
    pub notetype: Option<NoteKind>,
    pub deck: Option<String>,
    pub columns: Option<Vec<String>>,
    pub html: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub guid: Guid,
    pub deck: DeckName,
    pub body: NoteBody,
    /// Import order. `notes.id` stays guid-sorted. Zero is not stored.
    pub seq: u64,
}

/// Notes read from one file. `scheduling_rows` is a count of card rows seen in an apkg.
/// Text import sets it to 0. The count is never applied to memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    pub notes: Vec<Note>,
    pub skipped: u32,
    pub scheduling_rows: u32,
}
