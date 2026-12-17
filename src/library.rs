//! Roots, decks, and one import batch for the control card.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckRow {
    pub name: String,
    pub schedule: retention_popup::DeckSchedule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteLine {
    pub deck: String,
    pub prompt: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootRules {
    pub start: i64,
    pub end: i64,
    pub gap: i64,
    pub gap_seconds: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedRecord {
    pub record: u32,
    pub deck: String,
    pub seq: u64,
    pub hours: String,
    pub place: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileReport {
    pub name: String,
    pub added: u32,
    pub updated: u32,
    pub skipped: u32,
    pub refused: bool,
    pub detail: Vec<String>,
    pub created: Vec<String>,
    pub silent: Vec<String>,
    pub records: Vec<PlannedRecord>,
}

#[derive(Clone, Debug)]
pub struct ImportPlan {
    pub files: Vec<FileReport>,
    pub notes: Vec<retention_popup::Note>,
    pub decks_json: String,
    pub can_confirm: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    BadWindow,
    MissingRoot,
    MissingDeck,
    BadFileName,
    Failed,
    Exists,
    Full,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub id: String,
    pub decks: Vec<String>,
}

pub struct Catalog {
    data_dir: PathBuf,
    roots: Vec<String>,
    open: Option<String>,
    decks: Vec<DeckRow>,
    notes: Vec<NoteLine>,
    branches: Vec<Branch>,
}

impl Catalog {
    pub fn load(data_dir: &Path) -> Self {
        let mut catalog = Self {
            data_dir: data_dir.to_path_buf(),
            roots: list_roots(data_dir),
            open: None,
            decks: Vec::new(),
            notes: Vec::new(),
            branches: Vec::new(),
        };
        catalog.reload_branches();
        catalog
    }

    pub fn open_id(&self) -> Option<&str> {
        self.open.as_deref()
    }

    pub fn root_ids(&self) -> &[String] {
        &self.roots
    }

    pub fn decks(&self) -> &[DeckRow] {
        &self.decks
    }

    pub fn notes(&self) -> &[NoteLine] {
        &self.notes
    }

    pub fn branches(&self) -> &[Branch] {
        &self.branches
    }

    pub fn create_root(&mut self) -> Result<String, Error> {
        let id = fresh_root_id(&self.roots);
        retention_popup::open_root(&self.data_dir, &id).map_err(|_| Error::Failed)?;
        self.roots = list_roots(&self.data_dir);
        self.open(&id)?;
        Ok(id)
    }

    pub fn open(&mut self, id: &str) -> Result<(), Error> {
        if !self.roots.iter().any(|have| have == id) {
            return Err(Error::MissingRoot);
        }
        let decks = read_decks(&self.data_dir.join("roots").join(id))?;
        self.open = Some(id.to_string());
        self.decks = decks;
        self.refresh_notes();
        self.reload_branches();
        Ok(())
    }

    pub fn create_deck(&mut self) -> Result<String, Error> {
        self.open.as_ref().ok_or(Error::MissingRoot)?;
        let name = fresh_deck_name(&self.decks);
        let mut decks = self.decks.clone();
        decks.push(DeckRow {
            name: name.clone(),
            schedule: retention_popup::DeckSchedule::stopped(),
        });
        self.write_decks(&decks)?;
        self.decks = decks;
        self.reload_branches();
        Ok(name)
    }

    pub fn set_hours(&mut self, deck: &str, start: i64, end: i64, gap: i64) -> Result<(), Error> {
        self.open.as_ref().ok_or(Error::MissingRoot)?;
        checked_window(start, end, gap)?;
        let mut decks = self.decks.clone();
        let row = decks
            .iter_mut()
            .find(|row| row.name == deck)
            .ok_or(Error::MissingDeck)?;
        row.schedule.start = start;
        row.schedule.end = end;
        row.schedule.gap = gap;
        self.write_decks(&decks)?;
        self.decks = decks;
        Ok(())
    }

    pub fn set_on(&mut self, deck: &str, on: bool) -> Result<(), Error> {
        self.open.as_ref().ok_or(Error::MissingRoot)?;
        if on {
            let running = self
                .decks
                .iter()
                .filter(|row| row.schedule.on && row.name != deck)
                .count();
            if running >= 4 {
                return Err(Error::Full);
            }
        }
        let mut decks = self.decks.clone();
        let row = decks
            .iter_mut()
            .find(|row| row.name == deck)
            .ok_or(Error::MissingDeck)?;
        row.schedule.on = on;
        self.write_decks(&decks)?;
        self.decks = decks;
        Ok(())
    }

    pub fn plan_import(
        &self,
        paths: &[PathBuf],
        forms: &[retention_popup::SheetForm],
        into_deck: Option<&str>,
    ) -> Result<ImportPlan, String> {
        let id = self
            .open
            .clone()
            .ok_or_else(|| "Choose a library first.".to_string())?;
        let mut total = 0u64;
        for path in paths {
            let len = std::fs::metadata(path)
                .map_err(|err| format!("{}: {err}", path.display()))?
                .len();
            total = total.saturating_add(len);
        }
        if total > 32 * 1024 * 1024 {
            return Err("The selected files are larger than 32 MiB".to_string());
        }
        let root =
            retention_popup::open_root(&self.data_dir, &id).map_err(|err| err.to_string())?;
        let mut library = retention_popup::Library::new();
        for note in retention_popup::load_library_notes(&root).map_err(|err| err.to_string())? {
            library.insert(note, None);
        }
        let mut known: Vec<String> = self.decks.iter().map(|deck| deck.name.clone()).collect();
        let mut files = Vec::new();
        for (index, path) in paths.iter().enumerate() {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("file")
                .to_string();
            let mut report = FileReport {
                name: name.clone(),
                added: 0,
                updated: 0,
                skipped: 0,
                refused: false,
                detail: Vec::new(),
                created: Vec::new(),
                silent: Vec::new(),
                records: Vec::new(),
            };
            if path.extension().and_then(|ext| ext.to_str()) == Some("apkg") {
                if retention_popup::package_over_limit(path).map_err(|err| err.to_string())? {
                    return Err("The package collection is larger than 64 MiB".to_string());
                }
                let bytes = std::fs::read(path).map_err(|err| format!("{name}: {err}"))?;
                let import =
                    retention_popup::accept_apkg(&bytes).map_err(|err| format!("{name}: {err}"))?;
                report.skipped = import.skipped;
                for mut note in import.notes {
                    if let Some(target) = into_deck {
                        note.deck = retention_popup::DeckName::new(target.to_string())
                            .ok_or_else(|| "Choose a deck first.".to_string())?;
                    }
                    match retention_popup::apply_notes(&mut library, note) {
                        Ok(effect) => record_effect(&mut report, &mut known, &self.decks, effect),
                        Err(err) => return Err(format!("{name}: {err}")),
                    }
                }
            } else {
                let bytes = std::fs::read(path).map_err(|err| format!("{name}: {err}"))?;
                let text =
                    std::str::from_utf8(&bytes).map_err(|_| format!("{name} is not utf-8"))?;
                let mut form = forms
                    .get(index)
                    .cloned()
                    .unwrap_or(retention_popup::SheetForm {
                        separator: None,
                        notetype: None,
                        deck: None,
                        columns: None,
                        row1_names: false,
                        duplicate: retention_popup::Duplicate::Update { same_deck: false },
                    });
                if let Some(target) = into_deck {
                    form.deck = Some(target.to_string());
                }
                let sheet = retention_popup::accept_sheet(
                    text,
                    form.separator,
                    form.columns.clone(),
                    form.row1_names,
                )
                .map_err(|err| format!("{name}: {err}"))?;
                report.skipped += sheet.skipped;
                let rows = retention_popup::effects(&mut library, &sheet, &form)
                    .map_err(|err| format!("{name}: {err}"))?;
                for effect in rows {
                    record_effect(&mut report, &mut known, &self.decks, effect);
                }
            }
            files.push(report);
        }
        if library.notes().len() > 20_000 {
            return Err("The library would have more than 20,000 notes".to_string());
        }
        let mut decks = self.decks.clone();
        for name in &known {
            if decks.iter().any(|deck| &deck.name == name) {
                continue;
            }
            decks.push(DeckRow {
                name: name.clone(),
                schedule: retention_popup::DeckSchedule::stopped(),
            });
        }
        let can_confirm = files.iter().all(|file| !file.refused);
        Ok(ImportPlan {
            files,
            notes: library.notes().to_vec(),
            decks_json: render_decks(&decks),
            can_confirm,
        })
    }

    pub fn commit_import(&mut self, plan: &ImportPlan) -> Result<(), String> {
        if !plan.can_confirm {
            return Err("Confirm is off until the refused rows are left out.".to_string());
        }
        let id = self
            .open
            .clone()
            .ok_or_else(|| "Choose a library first.".to_string())?;
        let root =
            retention_popup::open_root(&self.data_dir, &id).map_err(|err| err.to_string())?;
        retention_popup::publish_library(&root, &plan.notes, &plan.decks_json)
            .map_err(|err| err.to_string())?;
        self.decks = read_decks(&self.data_dir.join("roots").join(id))
            .map_err(|_| "The deck list could not be read.".to_string())?;
        self.refresh_notes();
        self.reload_branches();
        Ok(())
    }

    pub fn rename_root(&mut self, from: &str, to: &str) -> Result<(), Error> {
        self.root_dir(from)?;
        let to = clean_id(to)?;
        if self.roots.iter().any(|have| have == &to) {
            return Err(Error::Exists);
        }
        let roots = self.data_dir.join("roots");
        std::fs::rename(roots.join(from), roots.join(&to)).map_err(|_| Error::Failed)?;
        self.roots = list_roots(&self.data_dir);
        if self.open.as_deref() == Some(from) {
            self.open = Some(to);
        }
        self.reload_branches();
        Ok(())
    }

    pub fn delete_root(&mut self, id: &str) -> Result<(), Error> {
        let dir = self.root_dir(id)?;
        std::fs::remove_dir_all(dir).map_err(|_| Error::Failed)?;
        self.roots = list_roots(&self.data_dir);
        if self.open.as_deref() == Some(id) {
            self.open = None;
            self.decks.clear();
            self.notes.clear();
        }
        self.reload_branches();
        Ok(())
    }

    pub fn root_rules(&self) -> Result<RootRules, Error> {
        let id = self.open.as_deref().ok_or(Error::MissingRoot)?;
        read_root_rules(&self.data_dir.join("roots").join(id).join("root.json"))
    }

    pub fn set_root_rules(&mut self, start: i64, end: i64, gap: i64) -> Result<(), Error> {
        let id = self.open.clone().ok_or(Error::MissingRoot)?;
        let path = self.data_dir.join("roots").join(&id).join("root.json");
        let mut rules = read_root_rules(&path).unwrap_or(RootRules {
            start: 540,
            end: 1080,
            gap: 45,
            gap_seconds: None,
        });
        checked_window(start, end, gap)?;
        rules.start = start;
        rules.end = end;
        rules.gap = gap;
        atomic_write(
            path.parent().ok_or(Error::Failed)?,
            "root.json",
            render_root(&rules).as_bytes(),
        )
    }

    pub fn rename_deck(&mut self, from: &str, to: &str) -> Result<(), Error> {
        let to = clean_name(to)?;
        if self.decks.iter().any(|row| row.name == to) {
            return Err(Error::Exists);
        }
        if !self.decks.iter().any(|row| row.name == from) {
            return Err(Error::MissingDeck);
        }
        let id = self.open.clone().ok_or(Error::MissingRoot)?;
        let root = retention_popup::open_root(&self.data_dir, &id).map_err(|_| Error::Failed)?;
        retention_popup::map_notes(&root, |note| {
            if note.deck.as_str() == from {
                if let Some(name) = retention_popup::DeckName::new(to.clone()) {
                    note.deck = name;
                }
            }
        })
        .map_err(|_| Error::Failed)?;
        let mut decks = self.decks.clone();
        let row = decks
            .iter_mut()
            .find(|row| row.name == from)
            .ok_or(Error::MissingDeck)?;
        row.name = to;
        self.write_decks(&decks)?;
        self.decks = decks;
        self.refresh_notes();
        self.reload_branches();
        Ok(())
    }

    pub fn delete_deck(&mut self, name: &str) -> Result<(), Error> {
        if !self.decks.iter().any(|row| row.name == name) {
            return Err(Error::MissingDeck);
        }
        let id = self.open.clone().ok_or(Error::MissingRoot)?;
        let root = retention_popup::open_root(&self.data_dir, &id).map_err(|_| Error::Failed)?;
        let target = name.to_string();
        retention_popup::retain_notes(&root, |note| note.deck.as_str() != target)
            .map_err(|_| Error::Failed)?;
        let decks: Vec<DeckRow> = self
            .decks
            .iter()
            .filter(|row| row.name != name)
            .cloned()
            .collect();
        self.write_decks(&decks)?;
        self.decks = decks;
        self.refresh_notes();
        self.reload_branches();
        Ok(())
    }

    fn reload_branches(&mut self) {
        let open = self.open.clone();
        let roots = self.root_ids().to_vec();
        let mut branches = Vec::with_capacity(roots.len());
        for id in roots {
            let decks = if open.as_deref() == Some(id.as_str()) {
                self.decks.iter().map(|deck| deck.name.clone()).collect()
            } else {
                read_decks(&self.data_dir.join("roots").join(&id))
                    .map(|rows| rows.into_iter().map(|row| row.name).collect())
                    .unwrap_or_default()
            };
            branches.push(Branch { id, decks });
        }
        self.branches = branches;
    }

    fn refresh_notes(&mut self) {
        let Some(id) = self.open.clone() else {
            self.notes.clear();
            return;
        };
        let Ok(root) = retention_popup::open_root(&self.data_dir, &id) else {
            self.notes.clear();
            return;
        };
        let Ok(notes) = retention_popup::load_library_notes(&root) else {
            self.notes.clear();
            return;
        };
        self.notes = notes
            .iter()
            .map(|note| NoteLine {
                deck: note.deck.as_str().to_string(),
                prompt: lead(&note.body),
            })
            .collect();
    }

    fn root_dir(&self, id: &str) -> Result<PathBuf, Error> {
        if !self.roots.iter().any(|have| have == id) {
            return Err(Error::MissingRoot);
        }
        Ok(self.data_dir.join("roots").join(id))
    }

    pub fn export_notes(&mut self) -> Result<PathBuf, Error> {
        let id = self.open.clone().ok_or(Error::MissingRoot)?;
        let root = retention_popup::open_root(&self.data_dir, &id).map_err(|_| Error::Failed)?;
        let text = retention_popup::export_text(&root).map_err(|_| Error::Failed)?;
        let dir = self.data_dir.join("exports");
        let name = format!("{id}.txt");
        atomic_write(&dir, &name, text.as_bytes())?;
        Ok(dir.join(name))
    }

    fn write_decks(&self, decks: &[DeckRow]) -> Result<(), Error> {
        let id = self.open.as_deref().ok_or(Error::MissingRoot)?;
        let dir = self.data_dir.join("roots").join(id);
        atomic_write(&dir, "decks.json", render_decks(decks).as_bytes())
    }
}

fn lead(body: &retention_popup::NoteBody) -> String {
    let text = match body {
        retention_popup::NoteBody::Basic { front, .. }
        | retention_popup::NoteBody::Reversed { front, .. } => front.as_str(),
        retention_popup::NoteBody::Cloze { text } => text.as_str(),
        retention_popup::NoteBody::Choice { prompt, .. } => prompt.as_str(),
    };
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = flat.chars();
    let short: String = chars.by_ref().take(120).collect();
    if chars.next().is_some() {
        format!("{short}…")
    } else {
        short
    }
}

fn clean_id(value: &str) -> Result<String, Error> {
    let value = value.trim();
    if value.is_empty() || value.contains('/') || value.contains("..") {
        Err(Error::BadFileName)
    } else {
        Ok(value.to_string())
    }
}

fn clean_name(value: &str) -> Result<String, Error> {
    let value = value.trim();
    if value.is_empty() || value.contains('\n') || value.contains('\t') {
        Err(Error::BadFileName)
    } else {
        Ok(value.to_string())
    }
}

fn checked_window(start: i64, end: i64, gap: i64) -> Result<(), Error> {
    let (start_i, end_i, gap_i) = (
        i32::try_from(start).map_err(|_| Error::BadWindow)?,
        i32::try_from(end).map_err(|_| Error::BadWindow)?,
        i32::try_from(gap).map_err(|_| Error::BadWindow)?,
    );
    if retention_popup::Window::new(start_i, end_i).is_none()
        || retention_popup::Gap::new(gap_i).is_none()
    {
        Err(Error::BadWindow)
    } else {
        Ok(())
    }
}

fn read_root_rules(path: &Path) -> Result<RootRules, Error> {
    let text = std::fs::read_to_string(path).map_err(|_| Error::Failed)?;
    let conn = Connection::open_in_memory().map_err(|_| Error::Failed)?;
    let (start, end, gap, gap_seconds): (Option<i64>, Option<i64>, Option<i64>, Option<i64>) =
        conn.query_row(
            "SELECT json_extract(?1, '$.start'), json_extract(?1, '$.end'), json_extract(?1, '$.gap'), json_extract(?1, '$.gap_seconds')",
            params![text],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .map_err(|_| Error::Failed)?;
    Ok(RootRules {
        start: start.ok_or(Error::Failed)?,
        end: end.ok_or(Error::Failed)?,
        gap: gap.ok_or(Error::Failed)?,
        gap_seconds,
    })
}

fn render_root(rules: &RootRules) -> String {
    match rules.gap_seconds {
        Some(seconds) => format!(
            r#"{{"start":{},"end":{},"gap":{},"gap_seconds":{seconds}}}"#,
            rules.start, rules.end, rules.gap
        ),
        None => format!(
            r#"{{"start":{},"end":{},"gap":{}}}"#,
            rules.start, rules.end, rules.gap
        ),
    }
}

fn list_roots(data_dir: &Path) -> Vec<String> {
    let mut names = Vec::new();
    let Ok(entries) = std::fs::read_dir(data_dir.join("roots")) else {
        return names;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_dir() {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        names.push(name);
    }
    names.sort();
    names
}

fn fresh_root_id(roots: &[String]) -> String {
    let mut n = 1u32;
    loop {
        let id = format!("r{n}");
        if !roots.iter().any(|have| have == &id) {
            return id;
        }
        n += 1;
    }
}

fn fresh_deck_name(decks: &[DeckRow]) -> String {
    let mut n = 1u32;
    loop {
        let name = if n == 1 {
            "Deck".to_string()
        } else {
            format!("Deck {n}")
        };
        if !decks.iter().any(|row| row.name == name) {
            return name;
        }
        n += 1;
    }
}

fn record_effect(
    report: &mut FileReport,
    known: &mut Vec<String>,
    decks: &[DeckRow],
    effect: retention_popup::RowEffect,
) {
    match effect {
        retention_popup::RowEffect::Add { deck, seq, record } => {
            report.added += 1;
            let created = note_deck(report, known, decks, &deck);
            let hours = if created {
                let stopped = retention_popup::DeckSchedule::stopped();
                format!("{}–{}", clock(stopped.start), clock(stopped.end))
            } else {
                String::new()
            };
            report.records.push(PlannedRecord {
                record,
                deck: deck.clone(),
                seq,
                hours,
                place: format!("new in {deck}"),
            });
        }
        retention_popup::RowEffect::Update { deck, seq, record } => {
            report.updated += 1;
            report.records.push(PlannedRecord {
                record,
                deck: deck.clone(),
                seq,
                hours: String::new(),
                place: format!("stays in {deck}"),
            });
        }
        retention_popup::RowEffect::Skip { reason } => {
            report.skipped += 1;
            report.detail.push(reason);
        }
        retention_popup::RowEffect::Refuse { reason }
        | retention_popup::RowEffect::Prompt { reason } => {
            report.refused = true;
            report.detail.push(reason);
        }
    }
}

fn clock(minute: i64) -> String {
    let minute = minute.clamp(0, 24 * 60);
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

fn note_deck(
    report: &mut FileReport,
    known: &mut Vec<String>,
    decks: &[DeckRow],
    deck: &str,
) -> bool {
    let created = !known.iter().any(|name| name == deck);
    if created {
        known.push(deck.to_string());
        report.created.push(deck.to_string());
    }
    let running = decks
        .iter()
        .find(|row| row.name == deck)
        .is_some_and(|row| row.schedule.on);
    if !running && !report.silent.iter().any(|name| name == deck) {
        report.silent.push(deck.to_string());
    }
    created
}

fn read_decks(dir: &Path) -> Result<Vec<DeckRow>, Error> {
    let path = dir.join("decks.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err(Error::Failed),
    };
    let root = std::fs::read_to_string(dir.join("root.json")).unwrap_or_default();
    let inherited = retention_popup::hours_from_root(&root);
    let records = retention_popup::parse_decks(&text, inherited).map_err(|_| Error::Failed)?;
    Ok(records
        .into_iter()
        .map(|record| DeckRow {
            name: record.name,
            schedule: record.schedule,
        })
        .collect())
}

fn render_decks(decks: &[DeckRow]) -> String {
    let records: Vec<retention_popup::DeckRecord> = decks
        .iter()
        .map(|deck| retention_popup::DeckRecord {
            name: deck.name.clone(),
            schedule: deck.schedule.clone(),
        })
        .collect();
    retention_popup::render_decks(&records)
}

fn atomic_write(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), Error> {
    std::fs::create_dir_all(dir).map_err(|_| Error::Failed)?;
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::write(&tmp, bytes).map_err(|_| Error::Failed)?;
    std::fs::rename(&tmp, dir.join(name)).map_err(|_| Error::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("retention-library-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn reopen(dir: &Path, id: &str) -> Catalog {
        let mut catalog = Catalog::load(dir);
        catalog.open(id).unwrap();
        catalog
    }

    fn row(name: &str, on: bool, start: i64, end: i64, gap: i64) -> DeckRow {
        DeckRow {
            name: name.into(),
            schedule: retention_popup::DeckSchedule {
                on,
                start,
                end,
                gap,
            },
        }
    }

    #[test]
    fn saving_hours_keeps_the_run_flag() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        assert_eq!(catalog.create_root().unwrap(), "r1");
        assert_eq!(catalog.create_deck().unwrap(), "Deck");
        assert_eq!(catalog.decks(), &[row("Deck", false, 540, 1080, 45)]);
        catalog.set_hours("Deck", 600, 900, 20).unwrap();
        assert_eq!(catalog.decks(), &[row("Deck", false, 600, 900, 20)]);
        catalog.set_on("Deck", true).unwrap();
        catalog.set_hours("Deck", 540, 1080, 45).unwrap();
        assert_eq!(catalog.decks(), &[row("Deck", true, 540, 1080, 45)]);
        assert_eq!(reopen(&dir, "r1").decks(), catalog.decks());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_fifth_running_deck_stays_off() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        catalog.create_root().unwrap();
        let mut names = Vec::new();
        for _ in 0..5 {
            names.push(catalog.create_deck().unwrap());
        }
        for name in &names[..4] {
            catalog.set_on(name, true).unwrap();
        }
        assert_eq!(catalog.set_on(&names[4], true), Err(Error::Full));
        assert!(!catalog.decks()[4].schedule.on);
        assert_eq!(
            catalog
                .decks()
                .iter()
                .filter(|deck| deck.schedule.on)
                .count(),
            4
        );
        assert_eq!(reopen(&dir, "r1").decks()[4].schedule.on, false);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn old_inherit_and_override_load_with_at_most_four_running() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        catalog.create_root().unwrap();
        let root = dir.join("roots/r1");
        std::fs::write(
            root.join("root.json"),
            r#"{"start":540,"end":1080,"gap_seconds":90}"#,
        )
        .unwrap();
        std::fs::write(
            root.join("decks.json"),
            r#"[
                {"name":"A","delivery":"inherit"},
                {"name":"B","delivery":{"start":100,"end":200,"gap":2}},
                {"name":"C","delivery":"inherit"},
                {"name":"D","delivery":"inherit"},
                {"name":"E","delivery":"inherit"}
            ]"#,
        )
        .unwrap();
        catalog.open("r1").unwrap();
        assert_eq!(catalog.decks()[0], row("A", true, 540, 1080, 1));
        assert_eq!(catalog.decks()[1], row("B", true, 100, 200, 2));
        assert!(catalog.decks()[2].schedule.on && catalog.decks()[3].schedule.on);
        assert_eq!(catalog.decks()[4], row("E", false, 540, 1080, 1));
        assert_eq!(
            catalog
                .decks()
                .iter()
                .filter(|deck| deck.schedule.on)
                .count(),
            4
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn equal_window_is_refused() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        catalog.create_root().unwrap();
        catalog.create_deck().unwrap();
        assert_eq!(
            catalog.set_hours("Deck", 540, 540, 45),
            Err(Error::BadWindow)
        );
        assert_eq!(catalog.decks(), &[row("Deck", false, 540, 1080, 45)]);
        assert_eq!(reopen(&dir, "r1").decks(), catalog.decks());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn import_exports_one_deck_and_a_second_import_does_not_duplicate() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        catalog.create_root().unwrap();
        commit_file(&mut catalog, &dir, include_str!("../fixtures/basic.txt"));
        let exported = catalog.export_notes().unwrap();
        let text = std::fs::read_to_string(&exported).unwrap();
        assert!(text.contains("abc123XYZ0"));
        assert_eq!(exported, dir.join("exports/r1.txt"));
        assert_eq!(
            catalog.decks(),
            &[row("Spanish::Verbs", false, 540, 1080, 45)]
        );
        commit_file(&mut catalog, &dir, include_str!("../fixtures/basic.txt"));
        assert_eq!(catalog.decks().len(), 1);
        assert_eq!(catalog.decks()[0].name, "Spanish::Verbs");
        assert_eq!(catalog.create_deck().unwrap(), "Deck");
        assert_eq!(
            catalog.decks(),
            &[
                row("Spanish::Verbs", false, 540, 1080, 45),
                row("Deck", false, 540, 1080, 45),
            ]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn branches_list_each_library_and_its_decks() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        assert_eq!(catalog.create_root().unwrap(), "r1");
        assert_eq!(catalog.create_deck().unwrap(), "Deck");
        assert_eq!(catalog.create_root().unwrap(), "r2");
        assert_eq!(catalog.create_deck().unwrap(), "Deck");
        let expected = [
            Branch {
                id: "r1".into(),
                decks: vec!["Deck".into()],
            },
            Branch {
                id: "r2".into(),
                decks: vec!["Deck".into()],
            },
        ];
        assert_eq!(catalog.branches(), &expected);
        assert_eq!(Catalog::load(&dir).branches(), &expected);
        assert_eq!(catalog.open_id(), Some("r2"));
        catalog.delete_deck("Deck").unwrap();
        assert_eq!(catalog.branches()[0].id, "r1");
        assert_eq!(catalog.branches()[0].decks, vec!["Deck".to_string()]);
        assert_eq!(catalog.branches()[1].id, "r2");
        assert!(catalog.branches()[1].decks.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn second_root_keeps_the_first() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        assert_eq!(catalog.create_root().unwrap(), "r1");
        assert_eq!(catalog.create_root().unwrap(), "r2");
        assert!(catalog.root_ids().iter().any(|id| id == "r1"));
        assert!(catalog.root_ids().iter().any(|id| id == "r2"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rename_and_delete_root() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        catalog.create_root().unwrap();
        catalog.rename_root("r1", "notes").unwrap();
        assert_eq!(catalog.open_id(), Some("notes"));
        assert!(dir.join("roots/notes").is_dir());
        assert!(!dir.join("roots/r1").exists());
        catalog.set_root_rules(0, 1440, 10).unwrap();
        assert_eq!(
            catalog.root_rules().unwrap(),
            RootRules {
                start: 0,
                end: 1440,
                gap: 10,
                gap_seconds: None,
            }
        );
        assert_eq!(catalog.set_root_rules(10, 10, 10), Err(Error::BadWindow));
        assert_eq!(catalog.root_rules().unwrap().start, 0);
        catalog.delete_root("notes").unwrap();
        assert!(catalog.root_ids().is_empty());
        assert!(catalog.open_id().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rename_and_delete_deck_moves_notes() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        catalog.create_root().unwrap();
        commit_file(&mut catalog, &dir, include_str!("../fixtures/basic.txt"));
        catalog.set_hours("Spanish::Verbs", 600, 900, 20).unwrap();
        catalog.rename_deck("Spanish::Verbs", "Speech").unwrap();
        assert_eq!(catalog.decks()[0], row("Speech", false, 600, 900, 20));
        let text = std::fs::read_to_string(catalog.export_notes().unwrap()).unwrap();
        assert!(text.contains("abc123XYZ0"));
        assert!(text.contains("Speech"));
        assert!(!text.contains("Spanish::Verbs"));
        assert_eq!(catalog.decks().len(), 1);
        assert_eq!(catalog.decks()[0].name, "Speech");
        catalog.delete_deck("Speech").unwrap();
        let text = std::fs::read_to_string(catalog.export_notes().unwrap()).unwrap();
        assert!(!text.contains("abc123XYZ0"));
        assert!(catalog.decks().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_headerless_sheet_stays_unwritten_until_commit() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        catalog.create_root().unwrap();
        let path = dir.join("plain.txt");
        std::fs::write(&path, "hola\tadios\n").unwrap();
        let held = catalog.plan_import(&[path.clone()], &[], None).unwrap();
        assert!(!held.can_confirm);
        assert!(catalog.commit_import(&held).is_err());
        let notes = dir.join("roots/r1/collection.anki21");
        assert!(!notes.is_file());
        let form = retention_popup::SheetForm {
            separator: Some('\t'),
            notetype: Some(retention_popup::NoteKind::Basic),
            deck: Some("Words".to_string()),
            columns: None,
            row1_names: false,
            duplicate: retention_popup::Duplicate::Update { same_deck: false },
        };
        let plan = catalog.plan_import(&[path], &[form], None).unwrap();
        assert!(plan.can_confirm);
        catalog.commit_import(&plan).unwrap();
        let text = std::fs::read_to_string(catalog.export_notes().unwrap()).unwrap();
        assert!(text.contains("hola"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_second_import_keeps_the_deck_sequence_and_memory() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        catalog.create_root().unwrap();
        commit_file(&mut catalog, &dir, include_str!("../fixtures/basic.txt"));
        let root = retention_popup::open_root(&dir, "r1").unwrap();
        retention_popup::write_memory_row(
            &root,
            &retention_popup::MemoryRow {
                guid: "abc123XYZ0".into(),
                ord: 0,
                stability: 1.0,
                difficulty: 1.0,
                stability_fast: 1.0,
                due_unix: 20,
                opened_unix: 0,
                grade: 0,
            },
        )
        .unwrap();
        let before = retention_popup::load_library_notes(&root).unwrap();
        let edited = include_str!("../fixtures/basic.txt").replace("to speak", "hablar");
        commit_file(&mut catalog, &dir, &edited);
        let after = retention_popup::load_library_notes(&root).unwrap();
        assert_eq!(after[0].deck.as_str(), "Spanish::Verbs");
        assert_eq!(after[0].seq, before[0].seq);
        assert_eq!(retention_popup::memory_rows(&root).unwrap()[0].due_unix, 20);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn selected_files_over_32_mib_are_refused() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        catalog.create_root().unwrap();
        let path = dir.join("big.txt");
        std::fs::File::create(&path)
            .unwrap()
            .set_len(32 * 1024 * 1024 + 1)
            .unwrap();
        let err = catalog.plan_import(&[path], &[], None).unwrap_err();
        assert_eq!(err, "The selected files are larger than 32 MiB");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_library_over_20000_notes_is_refused() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        catalog.create_root().unwrap();
        let mut body = String::from(
            "#separator:Tab\n#notetype:Basic\n#deck:D\n#columns:Front\tBack\tguid\n#guid column:3\n",
        );
        for index in 0..20_001 {
            body.push_str(&format!("f{index}\tb\t{index:016x}\n"));
        }
        let path = dir.join("many.txt");
        std::fs::write(&path, body).unwrap();
        let err = catalog.plan_import(&[path], &[], None).unwrap_err();
        assert_eq!(err, "The library would have more than 20,000 notes");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_second_file_leaves_the_library_bytes_unchanged() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        catalog.create_root().unwrap();
        commit_file(&mut catalog, &dir, include_str!("../fixtures/basic.txt"));
        let root = dir.join("roots/r1");
        let notes = std::fs::read(root.join("collection.anki21")).unwrap();
        let decks = std::fs::read(root.join("decks.json")).unwrap();
        let bad = dir.join("bad.txt");
        std::fs::write(&bad, "\"open\n").unwrap();
        assert!(
            catalog
                .plan_import(&[dir.join("basic.txt"), bad], &[], None)
                .is_err()
        );
        assert_eq!(
            std::fs::read(root.join("collection.anki21")).unwrap(),
            notes
        );
        assert_eq!(std::fs::read(root.join("decks.json")).unwrap(), decks);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_off_deck_is_named_on_the_plan() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        catalog.create_root().unwrap();
        catalog.create_deck().unwrap();
        let path = dir.join("early.txt");
        std::fs::write(
            &path,
            "#separator:Tab\n#notetype:Basic\n#deck:Deck\n#columns:Front\tBack\none\ttwo\n",
        )
        .unwrap();
        let plan = catalog.plan_import(&[path.clone()], &[], None).unwrap();
        assert_eq!(plan.files[0].silent, vec!["Deck".to_string()]);
        catalog.set_on("Deck", true).unwrap();
        let running = catalog.plan_import(&[path], &[], None).unwrap();
        assert!(running.files[0].silent.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_text_row_that_names_another_deck_lands_in_the_open_deck() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        catalog.create_root().unwrap();
        catalog.create_deck().unwrap();
        let path = dir.join("row.txt");
        std::fs::write(
            &path,
            "#separator:Tab\n#notetype:Basic\n#deck column:3\n#columns:Front\tBack\tDeck\nhola\tadios\tOther\n",
        )
        .unwrap();
        let plan = catalog.plan_import(&[path], &[], Some("Deck")).unwrap();
        assert!(plan.can_confirm);
        assert!(plan.notes.iter().all(|note| note.deck.as_str() == "Deck"));
        catalog.commit_import(&plan).unwrap();
        assert!(catalog.notes().iter().all(|line| line.deck == "Deck"));
        assert!(catalog.notes().iter().any(|line| line.prompt == "hola"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_grammar_package_lists_in_the_deck_it_was_placed_in() {
        let dir = temp_dir();
        let mut catalog = Catalog::load(&dir);
        catalog.create_root().unwrap();
        catalog.create_deck().unwrap();
        let path = dir.join("grammar.apkg");
        std::fs::write(&path, two_note_package()).unwrap();
        let kept = catalog.plan_import(&[path.clone()], &[], None).unwrap();
        assert_eq!(kept.files[0].added, 2);
        assert_eq!(kept.notes[0].deck.as_str(), "Pack::One");
        let placed = catalog.plan_import(&[path], &[], Some("Deck")).unwrap();
        assert!(placed.notes.iter().all(|note| note.deck.as_str() == "Deck"));
        catalog.commit_import(&placed).unwrap();
        assert_eq!(catalog.notes().len(), 2);
        assert!(catalog.notes().iter().all(|line| line.deck == "Deck"));
        assert!(
            catalog
                .notes()
                .iter()
                .any(|line| line.prompt.contains("three cases"))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    fn two_note_package() -> Vec<u8> {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "
            CREATE TABLE col (id INTEGER PRIMARY KEY, models TEXT NOT NULL, decks TEXT NOT NULL);
            CREATE TABLE notes (id INTEGER PRIMARY KEY, guid TEXT NOT NULL, mid INTEGER NOT NULL, flds TEXT NOT NULL);
            CREATE TABLE cards (id INTEGER PRIMARY KEY, nid INTEGER NOT NULL, did INTEGER NOT NULL, ord INTEGER NOT NULL);
            ",
        )
        .unwrap();
        let models = r#"{"1":{"name":"Basic","flds":[{"name":"Front","ord":0},{"name":"Back","ord":1}],"tmpls":[{"name":"Card 1","ord":0}]}}"#;
        let decks = r#"{"1":{"name":"Default"},"2":{"name":"Pack::One"}}"#;
        conn.execute(
            "INSERT INTO col (id, models, decks) VALUES (1, ?1, ?2)",
            params![models, decks],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO notes (id, guid, mid, flds) VALUES (1, 'packone01', 1, ?1)",
            params!["Name the three cases\u{1f}Nominative, accusative, genitive"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO notes (id, guid, mid, flds) VALUES (2, 'packone02', 1, ?1)",
            params!["The other card\u{1f}back"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO cards (id, nid, did, ord) VALUES (1, 1, 2, 0), (2, 2, 2, 0)",
            [],
        )
        .unwrap();
        let sqlite = conn.serialize(rusqlite::MAIN_DB).unwrap();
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

    fn commit_file(catalog: &mut Catalog, dir: &Path, body: &str) {
        let path = dir.join("basic.txt");
        std::fs::write(&path, body).unwrap();
        let plan = catalog.plan_import(&[path], &[], None).unwrap();
        assert!(plan.can_confirm);
        catalog.commit_import(&plan).unwrap();
    }
}
