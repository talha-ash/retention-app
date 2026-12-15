use rusqlite::{Connection, params};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckSchedule {
    pub on: bool,
    pub start: i64,
    pub end: i64,
    pub gap: i64,
}

impl DeckSchedule {
    pub fn stopped() -> Self {
        Self {
            on: false,
            start: 540,
            end: 1080,
            gap: 45,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckRecord {
    pub name: String,
    pub schedule: DeckSchedule,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InheritedHours {
    pub start: i64,
    pub end: i64,
    pub gap: i64,
}

impl InheritedHours {
    pub fn stock() -> Self {
        Self {
            start: 540,
            end: 1080,
            gap: 45,
        }
    }
}

pub fn inherited_gap(gap: Option<i64>, gap_seconds: Option<i64>) -> i64 {
    if let Some(minutes) = gap {
        minutes
    } else {
        gap_seconds.unwrap_or(0).div_euclid(60).max(1)
    }
}

pub fn hours_from_root(text: &str) -> InheritedHours {
    let Ok(conn) = Connection::open_in_memory() else {
        return InheritedHours::stock();
    };
    let parsed: Result<(Option<i64>, Option<i64>, Option<i64>, Option<i64>), _> = conn.query_row(
        "SELECT json_extract(?1, '$.start'), json_extract(?1, '$.end'), json_extract(?1, '$.gap'), json_extract(?1, '$.gap_seconds')",
        params![text],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    );
    let Ok((start, end, gap, gap_seconds)) = parsed else {
        return InheritedHours::stock();
    };
    InheritedHours {
        start: start.unwrap_or(540),
        end: end.unwrap_or(1080),
        gap: inherited_gap(gap, gap_seconds),
    }
}

pub fn parse_decks(text: &str, inherited: InheritedHours) -> Result<Vec<DeckRecord>, String> {
    let conn = Connection::open_in_memory().map_err(|err| err.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT
                json_extract(value, '$.name'),
                json_type(value, '$.schedule'),
                json_extract(value, '$.schedule.on'),
                json_extract(value, '$.schedule.start'),
                json_extract(value, '$.schedule.end'),
                json_extract(value, '$.schedule.gap'),
                json_type(value, '$.delivery'),
                json_extract(value, '$.delivery'),
                json_extract(value, '$.delivery.start'),
                json_extract(value, '$.delivery.end'),
                json_extract(value, '$.delivery.gap')
             FROM json_each(?1)",
        )
        .map_err(|err| err.to_string())?;
    let rows = stmt
        .query_map(params![text], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, Option<i64>>(4)?,
                row.get::<_, Option<i64>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<i64>>(8)?,
                row.get::<_, Option<i64>>(9)?,
                row.get::<_, Option<i64>>(10)?,
            ))
        })
        .map_err(|err| err.to_string())?;
    let mut decks = Vec::new();
    let mut converted = 0u32;
    for row in rows {
        let (name, schedule_kind, on, start, end, gap, delivery_kind, delivery, d_start, d_end, d_gap) =
            row.map_err(|err| err.to_string())?;
        let Some(name) = name.filter(|name| !name.is_empty()) else {
            return Err("missing deck name".to_string());
        };
        let schedule = if schedule_kind.as_deref() == Some("object") {
            DeckSchedule {
                on: on.ok_or_else(|| format!("{name} schedule needs on"))? != 0,
                start: start.ok_or_else(|| format!("{name} schedule needs start"))?,
                end: end.ok_or_else(|| format!("{name} schedule needs end"))?,
                gap: gap.ok_or_else(|| format!("{name} schedule needs gap"))?,
            }
        } else {
            let (start, end, gap) = match (delivery_kind.as_deref(), delivery.as_deref(), d_start, d_end, d_gap)
            {
                (Some("text"), Some("inherit"), _, _, _) => (inherited.start, inherited.end, inherited.gap),
                (Some("object"), _, Some(start), Some(end), Some(gap)) => (start, end, gap),
                _ => return Err(format!("{name} has no schedule")),
            };
            let on = converted < 4;
            converted += 1;
            DeckSchedule { on, start, end, gap }
        };
        decks.push(DeckRecord { name, schedule });
    }
    Ok(decks)
}

pub fn render_decks(decks: &[DeckRecord]) -> String {
    let parts: Vec<String> = decks
        .iter()
        .map(|deck| {
            let on = if deck.schedule.on { "true" } else { "false" };
            format!(
                r#"{{"name":"{}","schedule":{{"on":{on},"start":{},"end":{},"gap":{}}}}}"#,
                json_escape(&deck.name),
                deck.schedule.start,
                deck.schedule.end,
                deck.schedule.gap,
            )
        })
        .collect();
    format!("[{}]", parts.join(","))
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
