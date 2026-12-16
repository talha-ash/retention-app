//! The library screen. The saved rows stay in `Catalog`. This owns the unsaved draft.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::library::{self, Catalog};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Libraries,
    Inside(Focus),
    Settings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Focus {
    Library,
    Deck(String),
    Notes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pending {
    Root(String),
    Deck(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hours {
    start: i64,
    end: i64,
    gap: i64,
}

impl Hours {
    pub fn start(self) -> i64 {
        self.start
    }

    pub fn end(self) -> i64 {
        self.end
    }

    pub fn gap(self) -> i64 {
        self.gap
    }

    fn with_clock(self, start: i64, end: i64, gap: i64) -> Self {
        Self { start, end, gap }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Start,
    End,
    Gap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    Stay,
    Reload,
    ReloadAndClose,
}

pub struct ImportDraft {
    pub paths: Vec<PathBuf>,
    pub ask: Vec<bool>,
    pub forms: Vec<retention_popup::SheetForm>,
    pub plan: Result<library::ImportPlan, String>,
    pub faces: Vec<String>,
    /// `Some` puts every file in this deck. `None` keeps the deck named in the file.
    pub into_deck: Option<String>,
}

pub struct Editor {
    catalog: Catalog,
    selected: Option<String>,
    hours: Hours,
    status: String,
    place: Place,
    name: String,
    pending: Option<Pending>,
    draft: Option<ImportDraft>,
    import_target: Option<String>,
    cards_open: bool,
    collapsed: HashSet<String>,
}

impl Editor {
    pub fn load(data_dir: &Path) -> Self {
        Self {
            catalog: Catalog::load(data_dir),
            selected: None,
            hours: Hours {
                start: 540,
                end: 1080,
                gap: 45,
            },
            status: String::new(),
            place: Place::Libraries,
            name: String::new(),
            pending: None,
            draft: None,
            import_target: None,
            cards_open: false,
            collapsed: HashSet::new(),
        }
    }

    pub fn branch_open(&self, id: &str) -> bool {
        !self.collapsed.contains(id)
    }

    pub fn toggle_branch(&mut self, id: &str) {
        if !self.collapsed.remove(id) {
            self.collapsed.insert(id.to_string());
        }
    }

    pub fn new_deck_in(&mut self, id: &str) -> Follow {
        self.collapsed.remove(id);
        if self.catalog.open_id() != Some(id) {
            let follow = self.open_root(id);
            if follow != Follow::Reload {
                return follow;
            }
        }
        self.new_deck()
    }

    pub fn open_deck(&mut self, library: &str, deck: &str) -> Follow {
        self.collapsed.remove(library);
        let switched = self.catalog.open_id() != Some(library);
        if switched {
            let follow = self.open_root(library);
            if follow != Follow::Reload {
                return follow;
            }
        }
        self.edit_deck(deck);
        if switched {
            Follow::Reload
        } else {
            Follow::Stay
        }
    }

    pub fn cards_open(&self) -> bool {
        self.cards_open
    }

    pub fn toggle_cards(&mut self) {
        self.cards_open = !self.cards_open;
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    pub fn place(&self) -> &Place {
        &self.place
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn hours(&self) -> Hours {
        self.hours
    }

    pub fn pending(&self) -> Option<&Pending> {
        self.pending.as_ref()
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn set_status(&mut self, text: impl Into<String>) {
        self.status = text.into();
    }

    pub fn clear_status(&mut self) {
        self.status.clear();
    }

    pub fn open_saved(&mut self, id: &str) {
        let _ = self.catalog.open(id);
    }

    pub fn new_root(&mut self) -> Follow {
        match self.catalog.create_root() {
            Ok(id) => self.open_root(&id),
            Err(err) => self.fail(err),
        }
    }

    pub fn open_root(&mut self, id: &str) -> Follow {
        let opened = self.catalog.open(id);
        let follow = self.accept(opened);
        if follow == Follow::Reload {
            self.name = id.to_string();
            self.place = Place::Inside(Focus::Library);
            self.pending = None;
            self.selected = None;
        }
        follow
    }

    pub fn new_deck(&mut self) -> Follow {
        match self.catalog.create_deck() {
            Ok(name) => {
                let follow = self.accept(Ok(()));
                self.edit_deck(&name);
                follow
            }
            Err(err) => self.fail(err),
        }
    }

    pub fn edit_deck(&mut self, name: &str) {
        let row = self
            .catalog
            .decks()
            .iter()
            .find(|deck| deck.name == name)
            .cloned();
        let Some(row) = row else {
            return;
        };
        if !matches!(&self.place, Place::Inside(Focus::Deck(current)) if current == name) {
            self.cards_open = false;
        }
        self.hours = Hours {
            start: row.schedule.start,
            end: row.schedule.end,
            gap: row.schedule.gap,
        };
        self.selected = Some(name.to_string());
        self.name = name.to_string();
        self.place = Place::Inside(Focus::Deck(name.to_string()));
        self.pending = None;
        self.status.clear();
    }

    pub fn libraries(&mut self) {
        self.place = Place::Libraries;
        self.pending = None;
        self.status.clear();
    }

    pub fn settings(&mut self) {
        self.place = Place::Settings;
        self.pending = None;
        self.status.clear();
    }

    pub fn notes(&mut self) {
        self.place = Place::Inside(Focus::Notes);
        self.pending = None;
    }

    pub fn set_name(&mut self, text: impl Into<String>) {
        self.name = text.into();
    }

    pub fn run_deck(&mut self, name: &str) -> Follow {
        let Some(on) = self
            .catalog
            .decks()
            .iter()
            .find(|deck| deck.name == name)
            .map(|deck| deck.schedule.on)
        else {
            return self.fail(library::Error::MissingDeck);
        };
        match self.catalog.set_on(name, !on) {
            Ok(()) => {
                self.status.clear();
                Follow::Reload
            }
            Err(err) => self.fail(err),
        }
    }

    pub fn nudge(&mut self, step: Step, up: bool) {
        let (start, end, gap) = (self.hours.start(), self.hours.end(), self.hours.gap());
        let (start, end, gap) = match (step, up) {
            (Step::Start, true) => (slide(start, 30, 0, 1440), end, gap),
            (Step::Start, false) => (slide(start, -30, 0, 1440), end, gap),
            (Step::End, true) => (start, slide(end, 30, 0, 1440), gap),
            (Step::End, false) => (start, slide(end, -30, 0, 1440), gap),
            (Step::Gap, true) => (start, end, slide(gap, 5, 1, 1440)),
            (Step::Gap, false) => (start, end, slide(gap, -5, 1, 1440)),
        };
        self.hours = self.hours.with_clock(start, end, gap);
    }

    pub fn save_page(&mut self) -> Follow {
        if matches!(&self.place, Place::Inside(Focus::Library)) {
            let Some(id) = self.catalog.open_id().map(str::to_string) else {
                return Follow::Stay;
            };
            if self.name.trim() != id {
                let renamed = self.catalog.rename_root(&id, &self.name);
                return self.accept(renamed);
            }
            return Follow::Reload;
        }
        if matches!(&self.place, Place::Inside(Focus::Deck(_))) {
            let Some(name) = self.selected.clone() else {
                return Follow::Stay;
            };
            let saved = self.catalog.set_hours(
                &name,
                self.hours.start(),
                self.hours.end(),
                self.hours.gap(),
            );
            if self.accept(saved) != Follow::Reload {
                return Follow::Stay;
            }
            if self.name.trim() != name {
                let renamed = self.catalog.rename_deck(&name, &self.name);
                if self.accept(renamed) != Follow::Reload {
                    return Follow::Stay;
                }
                let current = self.name.trim().to_string();
                self.selected = Some(current.clone());
                self.place = Place::Inside(Focus::Deck(current));
            }
            return Follow::Reload;
        }
        Follow::Stay
    }

    pub fn draft(&self) -> Option<&ImportDraft> {
        self.draft.as_ref()
    }

    pub fn aim_import(&mut self, deck: Option<String>) {
        self.import_target = deck.filter(|name| !name.is_empty());
    }

    pub fn offer_files(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            self.import_target = None;
            return;
        }
        let mut forms = Vec::new();
        let mut ask = Vec::new();
        for path in &paths {
            let sheet = path.extension().and_then(|ext| ext.to_str()) != Some("apkg");
            let (form, needs) = if sheet {
                named_form(path)
            } else {
                (blank_form(), false)
            };
            forms.push(form);
            ask.push(needs);
        }
        self.draft = Some(ImportDraft {
            paths,
            ask,
            forms,
            plan: Ok(library::ImportPlan {
                files: Vec::new(),
                notes: Vec::new(),
                decks_json: String::new(),
                can_confirm: false,
            }),
            faces: Vec::new(),
            into_deck: self.import_target.take(),
        });
        self.replan();
    }

    pub fn set_separator(&mut self, index: usize, separator: char) {
        if let Some(form) = self.form_mut(index) {
            form.separator = Some(separator);
        }
        self.replan();
    }

    pub fn set_kind(&mut self, index: usize, kind: Option<retention_popup::NoteKind>) {
        if let Some(form) = self.form_mut(index) {
            form.notetype = kind;
        }
        self.replan();
    }

    pub fn set_deck(&mut self, index: usize, deck: String) {
        if let Some(form) = self.form_mut(index) {
            let trimmed = deck.trim().to_string();
            form.deck = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
        }
        self.replan();
    }

    pub fn set_columns(&mut self, index: usize, text: String) {
        if let Some(form) = self.form_mut(index) {
            let columns: Vec<String> = text
                .split(',')
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty())
                .collect();
            form.columns = if columns.is_empty() {
                None
            } else {
                Some(columns)
            };
        }
        self.replan();
    }

    pub fn toggle_row1(&mut self, index: usize) {
        if let Some(form) = self.form_mut(index) {
            form.row1_names = !form.row1_names;
        }
        self.replan();
    }

    pub fn set_duplicate(&mut self, index: usize, duplicate: retention_popup::Duplicate) {
        if let Some(form) = self.form_mut(index) {
            form.duplicate = duplicate;
        }
        self.replan();
    }

    pub fn cancel_import(&mut self) {
        self.draft = None;
    }

    pub fn confirm_import(&mut self) -> Follow {
        let plan = {
            let Some(draft) = self.draft.as_ref() else {
                return Follow::Stay;
            };
            let Ok(plan) = draft.plan.clone() else {
                return Follow::Stay;
            };
            if !plan.can_confirm {
                return Follow::Stay;
            }
            plan
        };
        match self.catalog.commit_import(&plan) {
            Ok(()) => {
                self.status = result_text(&plan);
                self.draft = None;
                Follow::Reload
            }
            Err(err) => {
                self.status = err;
                Follow::Stay
            }
        }
    }

    pub fn export(&mut self) -> Follow {
        match self.catalog.export_notes() {
            Ok(path) => {
                self.status = path.display().to_string();
                Follow::Stay
            }
            Err(err) => self.fail(err),
        }
    }

    fn form_mut(&mut self, index: usize) -> Option<&mut retention_popup::SheetForm> {
        self.draft.as_mut()?.forms.get_mut(index)
    }

    fn replan(&mut self) {
        let Some(draft) = self.draft.as_ref() else {
            return;
        };
        let paths = draft.paths.clone();
        let forms = draft.forms.clone();
        let into_deck = draft.into_deck.clone();
        let plan = self
            .catalog
            .plan_import(&paths, &forms, into_deck.as_deref());
        let faces = preview_faces(&paths, &forms);
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        draft.plan = plan;
        draft.faces = faces;
    }

    pub fn ask_delete(&mut self) {
        self.pending = match &self.place {
            Place::Inside(Focus::Library) => self
                .catalog
                .open_id()
                .map(|id| Pending::Root(id.to_string())),
            Place::Inside(Focus::Deck(_)) => self.selected.clone().map(Pending::Deck),
            _ => None,
        };
    }

    pub fn cancel_delete(&mut self) {
        self.pending = None;
    }

    pub fn confirm_delete(&mut self) -> Follow {
        let Some(pending) = self.pending.take() else {
            return Follow::Stay;
        };
        match pending {
            Pending::Root(id) => {
                let removed = self.catalog.delete_root(&id);
                let follow = self.accept(removed);
                if follow == Follow::Reload && self.catalog.open_id().is_none() {
                    self.libraries();
                    self.selected = None;
                    Follow::ReloadAndClose
                } else {
                    follow
                }
            }
            Pending::Deck(name) => {
                let removed = self.catalog.delete_deck(&name);
                let follow = self.accept(removed);
                if follow == Follow::Reload {
                    self.selected = None;
                    self.place = Place::Inside(Focus::Library);
                    if let Some(id) = self.catalog.open_id().map(str::to_string) {
                        let _ = self.open_root(&id);
                    }
                }
                follow
            }
        }
    }

    fn accept(&mut self, result: Result<(), library::Error>) -> Follow {
        match result {
            Ok(()) => {
                self.status.clear();
                Follow::Reload
            }
            Err(err) => self.fail(err),
        }
    }

    fn fail(&mut self, err: library::Error) -> Follow {
        self.status = status_line(err).to_string();
        Follow::Stay
    }
}

fn slide(value: i64, step: i64, low: i64, high: i64) -> i64 {
    value.saturating_add(step).clamp(low, high)
}

fn blank_form() -> retention_popup::SheetForm {
    retention_popup::SheetForm {
        separator: None,
        notetype: None,
        deck: None,
        columns: None,
        row1_names: false,
        duplicate: retention_popup::Duplicate::Update { same_deck: false },
    }
}

fn named_form(path: &Path) -> (retention_popup::SheetForm, bool) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (blank_form(), true);
    };
    let Ok(file) = retention_popup::accept_text(&text) else {
        return (blank_form(), true);
    };
    let ready = file.separator_named
        && file.notetype.is_some()
        && file.deck.is_some()
        && file.columns.is_some();
    (retention_popup::SheetForm::from_file(&file), !ready)
}

fn result_text(plan: &library::ImportPlan) -> String {
    let mut lines = Vec::new();
    for file in &plan.files {
        lines.push(format!(
            "{}: {} added, {} updated, {} skipped",
            file.name, file.added, file.updated, file.skipped
        ));
        if file.refused {
            lines.push(format!("{} refused", file.name));
        }
        for reason in &file.detail {
            lines.push(format!("{}: {reason}", file.name));
        }
        for deck in &file.created {
            lines.push(format!("created {deck}"));
        }
        for deck in &file.silent {
            lines.push(format!("{deck}: its new cards will not show"));
        }
        for record in &file.records {
            lines.push(format!("{}: {}", file.name, record.place));
            if !record.hours.is_empty() {
                lines.push(format!("{} uses {}", record.deck, record.hours));
            }
        }
    }
    lines.join("\n")
}

fn preview_faces(paths: &[PathBuf], forms: &[retention_popup::SheetForm]) -> Vec<String> {
    paths
        .iter()
        .enumerate()
        .map(|(index, path)| {
            if path.extension().and_then(|ext| ext.to_str()) == Some("apkg") {
                return "Package notes keep the deck named in the file.".to_string();
            }
            let Ok(text) = std::fs::read_to_string(path) else {
                return String::new();
            };
            let form = forms.get(index).cloned().unwrap_or_else(blank_form);
            let Ok(file) = retention_popup::accept_sheet(
                &text,
                form.separator,
                form.columns.clone(),
                form.row1_names,
            ) else {
                return String::new();
            };
            face_preview(&file)
        })
        .collect()
}

fn face_preview(file: &retention_popup::TextFile) -> String {
    let mut lines = Vec::new();
    if let Some(columns) = &file.columns {
        let unused: Vec<&str> = columns
            .iter()
            .map(String::as_str)
            .filter(|name| {
                !matches!(
                    *name,
                    "Front"
                        | "Back"
                        | "Text"
                        | "Prompt"
                        | "Choices"
                        | "Correct"
                        | "Explain"
                        | "guid"
                )
            })
            .collect();
        if !unused.is_empty() {
            lines.push(format!("{} unused", unused.join(", ")));
        }
    }
    for row in file.rows.iter().take(3) {
        let cells = row
            .fields
            .iter()
            .map(|(name, value)| format!("{name}: {value}"))
            .collect::<Vec<_>>()
            .join("  ");
        if !cells.is_empty() {
            lines.push(cells);
        }
        if let Some(body) = &row.body {
            lines.push(drawn_face(body));
        }
    }
    lines.join("\n")
}

fn drawn_face(body: &retention_popup::NoteBody) -> String {
    match body {
        retention_popup::NoteBody::Basic { front, .. }
        | retention_popup::NoteBody::Reversed { front, .. } => drawn(front),
        retention_popup::NoteBody::Cloze { text } => format!("{}  one face", drawn(text)),
        retention_popup::NoteBody::Choice {
            prompt,
            choices,
            correct,
            ..
        } => {
            let options = choices
                .iter()
                .map(|choice| {
                    let mark = if correct.iter().any(|id| id.as_str() == choice.id.as_str()) {
                        "*"
                    } else {
                        ""
                    };
                    format!("{mark}{}", choice.text)
                })
                .collect::<Vec<_>>()
                .join("; ");
            format!(
                "{}  {options}  Explain is stored and is not drawn",
                drawn(prompt)
            )
        }
    }
}

fn drawn(source: &str) -> String {
    crate::markdown::blocks(source)
        .into_iter()
        .map(|block| {
            let text = match block {
                crate::markdown::Block::Heading { text, .. }
                | crate::markdown::Block::Paragraph(text)
                | crate::markdown::Block::Item(text) => text,
            };
            crate::markdown::marks(&text)
                .into_iter()
                .map(|mark| match mark {
                    crate::markdown::Mark::Plain(text)
                    | crate::markdown::Mark::Strong(text)
                    | crate::markdown::Mark::Em(text) => text,
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn status_line(err: library::Error) -> &'static str {
    match err {
        library::Error::BadWindow => "The end has to be after the start.",
        library::Error::MissingRoot => "Choose a library first.",
        library::Error::MissingDeck => "That deck is gone.",
        library::Error::BadFileName => "That file cannot be imported.",
        library::Error::Failed => "That did not work.",
        library::Error::Exists => "That name is already used.",
        library::Error::Full => "Only 4 decks can run.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_screen_starts_at_nine() {
        let dir = scratch();
        let mut editor = Editor::load(&dir);
        assert_eq!(editor.hours().start(), 540);
        assert_eq!(editor.hours().end(), 1080);
        assert_eq!(editor.hours().gap(), 45);
        editor.nudge(Step::Start, true);
        editor.nudge(Step::Gap, true);
        assert_eq!(editor.hours().start(), 570);
        assert_eq!(editor.hours().gap(), 50);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn saving_a_deck_keeps_its_run_flag() {
        let dir = scratch();
        let mut editor = Editor::load(&dir);
        assert_eq!(editor.new_root(), Follow::Reload);
        assert_eq!(editor.new_deck(), Follow::Reload);
        assert_eq!(editor.selected(), Some("Deck"));
        assert!(!editor.catalog().decks()[0].schedule.on);
        editor.nudge(Step::Gap, true);
        assert_eq!(editor.save_page(), Follow::Reload);
        assert_eq!(editor.catalog().decks()[0].schedule.gap, 50);
        assert!(!editor.catalog().decks()[0].schedule.on);
        editor.edit_deck("Deck");
        assert_eq!(editor.hours().gap(), 50);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_fifth_deck_stays_off_and_says_so() {
        let dir = scratch();
        let mut editor = Editor::load(&dir);
        assert_eq!(editor.new_root(), Follow::Reload);
        for _ in 0..5 {
            assert_eq!(editor.new_deck(), Follow::Reload);
        }
        let id = editor.catalog().open_id().unwrap().to_string();
        editor.libraries();
        assert_eq!(editor.open_root(&id), Follow::Reload);
        let names: Vec<String> = editor
            .catalog()
            .decks()
            .iter()
            .map(|deck| deck.name.clone())
            .collect();
        for name in &names[..4] {
            assert_eq!(editor.run_deck(name), Follow::Reload);
        }
        assert_eq!(editor.run_deck(&names[4]), Follow::Stay);
        assert_eq!(editor.status(), "Only 4 decks can run.");
        assert!(!editor.catalog().decks()[4].schedule.on);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_window_that_ends_when_it_starts_stays_on_the_deck_page() {
        let dir = scratch();
        let mut editor = Editor::load(&dir);
        assert_eq!(editor.new_root(), Follow::Reload);
        assert_eq!(editor.new_deck(), Follow::Reload);
        for _ in 0..18 {
            editor.nudge(Step::End, false);
        }
        assert_eq!(editor.hours().end(), 540);
        assert_eq!(editor.save_page(), Follow::Stay);
        assert_eq!(editor.status(), "The end has to be after the start.");
        assert_eq!(editor.catalog().decks()[0].schedule.end, 1080);
        assert!(matches!(editor.place(), Place::Inside(Focus::Deck(_))));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn switching_decks_hides_the_card_list() {
        let dir = scratch();
        let mut editor = Editor::load(&dir);
        assert_eq!(editor.new_root(), Follow::Reload);
        assert_eq!(editor.new_deck(), Follow::Reload);
        assert_eq!(editor.new_deck(), Follow::Reload);
        assert!(!editor.cards_open());
        editor.edit_deck("Deck");
        assert!(!editor.cards_open());
        editor.toggle_cards();
        assert!(editor.cards_open());
        editor.edit_deck("Deck");
        assert!(editor.cards_open());
        editor.edit_deck("Deck 2");
        assert!(!editor.cards_open());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn deleting_the_open_library_leaves_the_library_list() {
        let dir = scratch();
        let mut editor = Editor::load(&dir);
        assert_eq!(editor.new_root(), Follow::Reload);
        let id = editor.catalog().open_id().unwrap().to_string();
        editor.ask_delete();
        assert_eq!(editor.confirm_delete(), Follow::ReloadAndClose);
        assert!(editor.catalog().open_id().is_none());
        assert!(!editor.catalog().root_ids().contains(&id));
        assert!(matches!(editor.place(), Place::Libraries));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn new_deck_in_adds_the_deck_in_that_library() {
        let dir = scratch();
        let mut editor = Editor::load(&dir);
        assert_eq!(editor.new_root(), Follow::Reload);
        assert_eq!(editor.new_root(), Follow::Reload);
        assert_eq!(editor.catalog().open_id(), Some("r2"));
        editor.toggle_branch("r1");
        assert_eq!(editor.new_deck_in("r1"), Follow::Reload);
        assert!(editor.branch_open("r1"));
        assert_eq!(editor.catalog().open_id(), Some("r1"));
        assert_eq!(editor.selected(), Some("Deck"));
        let branches = editor.catalog().branches();
        assert_eq!(branches[0].id, "r1");
        assert_eq!(branches[0].decks, vec!["Deck".to_string()]);
        assert_eq!(branches[1].id, "r2");
        assert!(branches[1].decks.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn open_deck_selects_that_deck_in_its_library() {
        let dir = scratch();
        let mut editor = Editor::load(&dir);
        assert_eq!(editor.new_root(), Follow::Reload);
        assert_eq!(editor.new_deck(), Follow::Reload);
        assert_eq!(editor.new_root(), Follow::Reload);
        assert_eq!(editor.catalog().open_id(), Some("r2"));
        editor.toggle_branch("r1");
        assert_eq!(editor.open_deck("r1", "Deck"), Follow::Reload);
        assert!(editor.branch_open("r1"));
        assert_eq!(editor.selected(), Some("Deck"));
        assert_eq!(
            editor.place(),
            &Place::Inside(Focus::Deck("Deck".to_string()))
        );
        assert_eq!(editor.catalog().open_id(), Some("r1"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_branch_starts_open_and_toggles_shut() {
        let dir = scratch();
        let mut editor = Editor::load(&dir);
        assert!(editor.branch_open("r1"));
        editor.toggle_branch("r1");
        assert!(!editor.branch_open("r1"));
        editor.toggle_branch("r1");
        assert!(editor.branch_open("r1"));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn scratch() -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("retention-editor-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
