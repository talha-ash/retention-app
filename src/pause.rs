//! Pause gate for one library. The sitting stays in memory. The file keeps the
//! pause mark, the start time, the shown card, and ungraded side entries.

use std::path::Path;

use rusqlite::{Connection, params};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardId {
    pub deck: String,
    pub guid: String,
    pub ord: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanCard {
    pub deck: String,
    pub guid: String,
    pub ord: i64,
    pub due_unix: i64,
    pub has_row: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetEntry {
    pub deck: String,
    pub guid: String,
    pub ord: i64,
    pub captured_due: i64,
    pub has_row: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defer {
    pub deck: String,
    pub guid: String,
    pub ord: i64,
    pub due_unix: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueUpdate {
    pub guid: String,
    pub ord: i64,
    pub captured_due: i64,
    pub new_due: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Running,
    Paused,
    Asking,
    Draining,
    Corrupt,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hold {
    phase: Phase,
    start_unix: i64,
    shown: Option<CardId>,
    set: Vec<SetEntry>,
    index: usize,
    defer: Vec<Defer>,
    root_id: Option<String>,
    cards: Vec<ScanCard>,
    graded: Vec<String>,
}

impl Hold {
    pub fn running() -> Self {
        Self {
            phase: Phase::Running,
            start_unix: 0,
            shown: None,
            set: Vec::new(),
            index: 0,
            defer: Vec::new(),
            root_id: None,
            cards: Vec::new(),
            graded: Vec::new(),
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn blocks_corner(&self) -> bool {
        matches!(
            self.phase,
            Phase::Paused | Phase::Asking | Phase::Draining | Phase::Corrupt
        )
    }

    pub fn root_id(&self) -> Option<&str> {
        self.root_id.as_deref()
    }

    pub fn set_root(&mut self, root_id: impl Into<String>) {
        self.root_id = Some(root_id.into());
    }

    pub fn defers(&self) -> &[Defer] {
        &self.defer
    }

    pub fn set(&self) -> &[SetEntry] {
        &self.set
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn cards(&self) -> &[ScanCard] {
        &self.cards
    }

    pub fn graded_decks(&self) -> &[String] {
        &self.graded
    }

    pub fn start_unix(&self) -> i64 {
        self.start_unix
    }

    pub fn remaining(&self) -> usize {
        self.set.len().saturating_sub(self.index)
    }

    pub fn entry(&self) -> Option<&SetEntry> {
        self.set.get(self.index)
    }

    pub fn log_phase(&self) -> &'static str {
        match self.phase {
            Phase::Running => "running",
            Phase::Paused => "paused",
            Phase::Asking => "asking",
            Phase::Draining => "draining",
            Phase::Corrupt => "corrupt",
        }
    }
}

pub fn load(dir: &Path) -> Hold {
    let path = dir.join("pause.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Hold::running(),
        Err(_) => return corrupt(),
    };
    parse(&text).unwrap_or_else(corrupt)
}

pub fn save(dir: &Path, hold: &Hold) -> std::io::Result<()> {
    if hold.phase == Phase::Running && hold.defer.is_empty() {
        return Err(std::io::Error::other("idle pause file"));
    }
    if hold.phase == Phase::Corrupt {
        return Err(std::io::Error::other("corrupt pause file"));
    }
    let tmp = dir.join("pause.json.tmp");
    std::fs::write(&tmp, render(hold))?;
    std::fs::rename(&tmp, dir.join("pause.json"))
}

pub fn delete_if_idle(dir: &Path, hold: &Hold) -> std::io::Result<()> {
    if hold.phase != Phase::Running || !hold.defer.is_empty() {
        return Ok(());
    }
    match std::fs::remove_file(dir.join("pause.json")) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

pub fn on_pause(
    hold: &Hold,
    now: i64,
    shown: Option<CardId>,
    cards: Vec<ScanCard>,
    root_id: &str,
) -> Hold {
    if matches!(hold.phase, Phase::Asking | Phase::Draining) {
        let mut next = hold.clone();
        next.phase = Phase::Paused;
        return next;
    }
    Hold {
        phase: Phase::Paused,
        start_unix: now,
        shown,
        set: Vec::new(),
        index: 0,
        defer: hold.defer.clone(),
        root_id: Some(root_id.to_string()),
        cards,
        graded: Vec::new(),
    }
}

pub fn on_resume(hold: &Hold, now: i64, cards: &[ScanCard]) -> Hold {
    if hold.phase == Phase::Corrupt {
        let mut next = Hold::running();
        next.root_id = hold.root_id.clone();
        return next;
    }
    if hold.phase != Phase::Paused {
        return hold.clone();
    }
    if !hold.set.is_empty() {
        let mut next = hold.clone();
        next.phase = if hold.index == 0 {
            Phase::Asking
        } else {
            Phase::Draining
        };
        return next;
    }
    let set = build_set(hold, cards, now);
    if set.is_empty() {
        let mut next = Hold::running();
        next.defer = hold.defer.clone();
        next.root_id = hold.root_id.clone();
        next.start_unix = hold.start_unix;
        return next;
    }
    Hold {
        phase: Phase::Asking,
        start_unix: hold.start_unix,
        shown: hold.shown.clone(),
        set,
        index: 0,
        defer: hold.defer.clone(),
        root_id: hold.root_id.clone(),
        cards: hold.cards.clone(),
        graded: Vec::new(),
    }
}

pub fn on_yes(hold: &Hold) -> Hold {
    let mut next = hold.clone();
    if next.phase == Phase::Asking {
        next.phase = Phase::Draining;
    }
    next
}

pub fn on_no(hold: &Hold, now: i64, has_row: &[bool]) -> (Hold, Vec<DueUpdate>) {
    let mut next = hold.clone();
    let mut updates = Vec::new();
    let due = now.saturating_add(86_400);
    for (offset, entry) in hold.set.iter().enumerate().skip(hold.index) {
        let row = has_row
            .get(offset - hold.index)
            .copied()
            .unwrap_or(entry.has_row);
        if row {
            updates.push(DueUpdate {
                guid: entry.guid.clone(),
                ord: entry.ord,
                captured_due: entry.captured_due,
                new_due: due,
            });
        } else {
            next.defer.retain(|item| {
                item.deck != entry.deck || item.guid != entry.guid || item.ord != entry.ord
            });
            next.defer.push(Defer {
                deck: entry.deck.clone(),
                guid: entry.guid.clone(),
                ord: entry.ord,
                due_unix: due,
            });
        }
    }
    (next, updates)
}

pub fn clear_declined(hold: &Hold) -> Hold {
    Hold {
        phase: Phase::Running,
        start_unix: hold.start_unix,
        shown: None,
        set: Vec::new(),
        index: 0,
        defer: hold.defer.clone(),
        root_id: hold.root_id.clone(),
        cards: Vec::new(),
        graded: Vec::new(),
    }
}

pub fn after_grade(hold: &Hold, deck: &str) -> Hold {
    let mut next = hold.clone();
    if !next.graded.iter().any(|name| name == deck) {
        next.graded.push(deck.to_string());
    }
    next.index = next.index.saturating_add(1);
    finish_if_done(next)
}

pub fn skip_entry(hold: &Hold) -> Hold {
    let mut next = hold.clone();
    next.index = next.index.saturating_add(1);
    next
}

pub fn end_queue(hold: &Hold) -> Hold {
    let mut next = hold.clone();
    next.phase = Phase::Running;
    next.shown = None;
    next.set.clear();
    next.index = 0;
    next.cards.clear();
    next
}

pub fn forget_defer(hold: &Hold, guid: &str, ord: i64) -> Hold {
    let mut next = hold.clone();
    next.defer
        .retain(|item| item.guid != guid || item.ord != ord);
    next
}

fn finish_if_done(mut hold: Hold) -> Hold {
    if hold.index < hold.set.len() {
        return hold;
    }
    hold.phase = Phase::Running;
    hold.shown = None;
    hold.set.clear();
    hold.index = 0;
    hold.cards.clear();
    hold
}

fn corrupt() -> Hold {
    let mut hold = Hold::running();
    hold.phase = Phase::Corrupt;
    hold
}

fn build_set(hold: &Hold, cards: &[ScanCard], now: i64) -> Vec<SetEntry> {
    let mut set = Vec::new();
    if let Some(shown) = &hold.shown {
        if let Some(card) = cards.iter().find(|card| same_id(card, shown)) {
            set.push(entry_from(card));
        }
    }
    let mut rest: Vec<&ScanCard> = cards
        .iter()
        .filter(|card| card.due_unix > hold.start_unix && card.due_unix <= now)
        .filter(|card| {
            hold.shown
                .as_ref()
                .is_none_or(|shown| !same_id(card, shown))
        })
        .collect();
    rest.sort_by(|left, right| {
        (left.due_unix, left.guid.as_str(), left.ord).cmp(&(
            right.due_unix,
            right.guid.as_str(),
            right.ord,
        ))
    });
    for card in rest {
        if set
            .iter()
            .any(|have| have.deck == card.deck && have.guid == card.guid && have.ord == card.ord)
        {
            continue;
        }
        set.push(entry_from(card));
    }
    set
}

fn same_id(card: &ScanCard, id: &CardId) -> bool {
    card.deck == id.deck && card.guid == id.guid && card.ord == id.ord
}

fn entry_from(card: &ScanCard) -> SetEntry {
    SetEntry {
        deck: card.deck.clone(),
        guid: card.guid.clone(),
        ord: card.ord,
        captured_due: card.due_unix,
        has_row: card.has_row,
    }
}

fn render(hold: &Hold) -> String {
    let phase = if hold.phase == Phase::Running {
        String::new()
    } else {
        r#","phase":"paused""#.to_string()
    };
    let shown = match &hold.shown {
        None => "null".to_string(),
        Some(card) => format!(
            r#"{{"deck":{},"guid":{},"ord":{}}}"#,
            json_string(&card.deck),
            json_string(&card.guid),
            card.ord
        ),
    };
    let mut defers = Vec::new();
    for item in &hold.defer {
        defers.push(format!(
            r#"{{"deck":{},"guid":{},"ord":{},"due_unix":{}}}"#,
            json_string(&item.deck),
            json_string(&item.guid),
            item.ord,
            item.due_unix
        ));
    }
    format!(
        "{{\"version\":1{phase},\"start_unix\":{},\"shown\":{shown},\"defer\":[{}]}}\n",
        hold.start_unix,
        defers.join(",")
    )
}

fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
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
    out.push('"');
    out
}

fn parse(text: &str) -> Option<Hold> {
    let conn = Connection::open_in_memory().ok()?;
    let (version, phase, start, deck, guid, ord, shown_type): (
        Option<i64>,
        Option<String>,
        Option<i64>,
        Option<String>,
        Option<String>,
        Option<i64>,
        Option<String>,
    ) = conn
        .query_row(
            "SELECT
                json_extract(?1, '$.version'),
                json_extract(?1, '$.phase'),
                json_extract(?1, '$.start_unix'),
                json_extract(?1, '$.shown.deck'),
                json_extract(?1, '$.shown.guid'),
                json_extract(?1, '$.shown.ord'),
                json_type(?1, '$.shown')",
            params![text],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            },
        )
        .ok()?;
    if version != Some(1) {
        return None;
    }
    let phase = match phase.as_deref() {
        None => Phase::Running,
        Some("paused") => Phase::Paused,
        _ => return None,
    };
    let shown = match shown_type.as_deref() {
        None | Some("null") => None,
        Some("object") => Some(CardId {
            deck: deck.filter(|deck| !deck.is_empty())?,
            guid: guid.filter(|guid| !guid.is_empty())?,
            ord: ord?,
        }),
        _ => return None,
    };
    let defer = parse_defers(&conn, text)?;
    if phase == Phase::Paused && start.is_none() {
        return None;
    }
    Some(Hold {
        phase,
        start_unix: start.unwrap_or(0),
        shown,
        set: Vec::new(),
        index: 0,
        defer,
        root_id: None,
        cards: Vec::new(),
        graded: Vec::new(),
    })
}

fn parse_defers(conn: &Connection, text: &str) -> Option<Vec<Defer>> {
    let mut stmt = conn
        .prepare(
            "SELECT
                json_extract(value, '$.deck'),
                json_extract(value, '$.guid'),
                json_extract(value, '$.ord'),
                json_extract(value, '$.due_unix')
             FROM json_each(json_extract(?1, '$.defer'))",
        )
        .ok()?;
    let rows = stmt
        .query_map(params![text], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, Option<i64>>(3)?,
            ))
        })
        .ok()?;
    let mut defer = Vec::new();
    for row in rows {
        let (deck, guid, ord, due) = row.ok()?;
        defer.push(Defer {
            deck: deck.filter(|deck| !deck.is_empty())?,
            guid: guid.filter(|guid| !guid.is_empty())?,
            ord: ord?,
            due_unix: due?,
        });
    }
    Some(defer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(deck: &str, guid: &str, ord: i64, due: i64, has_row: bool) -> ScanCard {
        ScanCard {
            deck: deck.into(),
            guid: guid.into(),
            ord,
            due_unix: due,
            has_row,
        }
    }

    fn shown(deck: &str, guid: &str, ord: i64) -> CardId {
        CardId {
            deck: deck.into(),
            guid: guid.into(),
            ord,
        }
    }

    #[test]
    fn set_keeps_the_shown_card_and_dues_inside_the_window() {
        let mut hold = Hold::running();
        hold = on_pause(
            &hold,
            100,
            Some(shown("A", "early", 0)),
            vec![
                card("A", "early", 0, 50, true),
                card("A", "before", 0, 40, true),
                card("A", "inside", 0, 150, true),
                card("B", "inside", 0, 150, true),
                card("A", "late", 0, 500, false),
                card("A", "never", 1, 0, false),
            ],
            "lib",
        );
        let resumed = on_resume(&hold, 200, hold.cards());
        let ids: Vec<_> = resumed
            .set()
            .iter()
            .map(|entry| (entry.deck.as_str(), entry.guid.as_str(), entry.ord))
            .collect();
        assert_eq!(
            ids,
            vec![("A", "early", 0), ("A", "inside", 0), ("B", "inside", 0)]
        );
        assert_eq!(resumed.phase(), Phase::Asking);
    }

    #[test]
    fn quoted_deck_name_roundtrips() {
        let dir = std::env::temp_dir().join(format!("retention-pause-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut hold = Hold::running();
        hold.set_root("lib");
        hold.phase = Phase::Running;
        hold.defer.push(Defer {
            deck: "say \"hi\"".into(),
            guid: "g\"1".into(),
            ord: 0,
            due_unix: 9,
        });
        save(&dir, &hold).unwrap();
        let loaded = load(&dir);
        assert_eq!(loaded.phase(), Phase::Running);
        assert_eq!(loaded.defers(), hold.defers());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn second_pause_keeps_the_set() {
        let cards = vec![card("A", "early", 0, 50, true)];
        let hold = on_pause(&Hold::running(), 100, Some(shown("A", "early", 0)), cards.clone(), "lib");
        let asking = on_resume(&hold, 200, &cards);
        let again = on_pause(&asking, 300, None, Vec::new(), "lib");
        assert_eq!(again.phase(), Phase::Paused);
        assert_eq!(again.start_unix(), 100);
        assert_eq!(again.set(), asking.set());
        assert_eq!(again.index(), 0);
        let cards = vec![
            card("A", "early", 0, 50, true),
            card("A", "inside", 0, 150, true),
        ];
        let hold = on_pause(&Hold::running(), 100, Some(shown("A", "early", 0)), cards.clone(), "lib");
        let draining = on_yes(&on_resume(&hold, 200, &cards));
        let mid = after_grade(&draining, "A");
        let paused = on_pause(&mid, 400, None, Vec::new(), "lib");
        assert_eq!(paused.phase(), Phase::Paused);
        assert_eq!(paused.start_unix(), 100);
        assert_eq!(paused.set(), mid.set());
        assert_eq!(paused.index(), 1);
    }

    #[test]
    fn decline_of_a_new_card_stays_asking_and_replaces_a_defer() {
        let cards = vec![card("A", "new", 0, 0, false)];
        let hold = on_pause(&Hold::running(), 100, Some(shown("A", "new", 0)), cards.clone(), "lib");
        let asking = on_resume(&hold, 200, &cards);
        let (once, updates) = on_no(&asking, 200, &[false]);
        assert!(updates.is_empty());
        assert_eq!(once.phase(), Phase::Asking);
        assert_eq!(once.defers()[0].due_unix, 200 + 86_400);
        let (twice, _) = on_no(&once, 300, &[false]);
        assert_eq!(twice.defers().len(), 1);
        assert_eq!(twice.defers()[0].due_unix, 300 + 86_400);
    }
}
