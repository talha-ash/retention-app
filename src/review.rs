use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};

use crate::session;
use retention_popup::Grade;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub fn label(self) -> &'static str {
        match self {
            Corner::TopLeft => "Top left",
            Corner::TopRight => "Top right",
            Corner::BottomLeft => "Bottom left",
            Corner::BottomRight => "Bottom right",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Card {
    Prompt {
        text: String,
    },
    Answer {
        prompt: String,
        answer: String,
    },
    Choice {
        prompt: String,
        choices: Vec<(String, String)>,
        picked: Vec<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Today {
    pub count: u32,
    pub ceiling: u32,
    pub waiting: u32,
    pub unreadable: bool,
    pub can_show: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tick {
    Wait,
    Open(Card),
    Hold(Card),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Save {
    Done,
    MemoryOnly,
    Held,
}

pub struct Act {
    pub saved: bool,
    pub close_corner: bool,
    pub open_corner: bool,
    /// True only after a pause, resume, or decline `pause.json` save.
    pub log: bool,
}

impl Act {
    fn idle() -> Self {
        Self {
            saved: false,
            close_corner: false,
            open_corner: false,
            log: false,
        }
    }

    fn of(saved: bool, close_corner: bool, open_corner: bool, log: bool) -> Self {
        Self {
            saved,
            close_corner,
            open_corner,
            log,
        }
    }
}

pub enum TickGate {
    Close,
    Leave,
    Show,
}

pub struct Review {
    corner: Corner,
    session: Option<Loaded>,
    open: Option<OpenCard>,
    hold: crate::pause::Hold,
    data_dir: Option<PathBuf>,
    loaded_root: Option<String>,
    hold_faces: Vec<Face>,
    hold_study: Option<Loaded>,
    gaps_armed: bool,
    shown_written: bool,
    next_is_new: bool,
    last_popup: Option<i64>,
    pending_back: Option<String>,
    today_count: u32,
    today_day: Option<String>,
    today_bad: bool,
}

impl Review {
    pub fn new() -> Self {
        Self {
            corner: Corner::TopRight,
            session: None,
            open: None,
            hold: crate::pause::Hold::running(),
            data_dir: None,
            loaded_root: None,
            hold_faces: Vec::new(),
            hold_study: None,
            gaps_armed: false,
            shown_written: false,
            next_is_new: true,
            last_popup: None,
            pending_back: None,
            today_count: 0,
            today_day: None,
            today_bad: false,
        }
    }

    pub fn today(&self, now: i64, offset: i64) -> Today {
        let Some(loaded) = self.session.as_ref() else {
            return Today {
                count: 0,
                ceiling: 0,
                waiting: 0,
                unreadable: false,
                can_show: 0,
            };
        };
        let day = civil_day(now, offset);
        let count = if self.today_day.as_deref() == Some(day.as_str()) {
            self.today_count
        } else {
            0
        };
        let ceiling = ceiling(loaded.rules.start, loaded.rules.end, loaded.rules.gap_secs);
        let waiting = waiting_cards(&loaded.fresh, &loaded.rules);
        let left = remaining(loaded.rules.start, loaded.rules.end, loaded.rules.gap_secs, now, offset);
        let room = ceiling.saturating_sub(count);
        Today {
            count,
            ceiling,
            waiting,
            unreadable: self.today_bad,
            can_show: room.min(left).min(waiting),
        }
    }

    pub fn choose_root(data_dir: &Path, requested: Option<&str>) -> Option<String> {
        if let Some(id) = requested.filter(|id| !id.is_empty()) {
            return Some(id.to_string());
        }
        let mut names = Vec::new();
        let entries = std::fs::read_dir(data_dir.join("roots")).ok()?;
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
        if names.len() == 1 { names.pop() } else { None }
    }

    pub fn load(&mut self, data_dir: &Path, root_id: &str) -> bool {
        self.data_dir = Some(data_dir.to_path_buf());
        let leaving = self.hold.root_id().is_some()
            && self.loaded_root.as_deref() == self.hold.root_id()
            && self.hold.root_id() != Some(root_id);
        if leaving {
            self.hold_study = self.session.take();
        }
        let root_dir = data_dir.join("roots").join(root_id);
        let file = crate::pause::load(&root_dir);
        let defers = if self.hold.root_id() == Some(root_id) || self.hold.root_id().is_none() {
            if self.hold.root_id().is_none() {
                file.defers().to_vec()
            } else {
                self.hold.defers().to_vec()
            }
        } else {
            file.defers().to_vec()
        };
        match load_state(data_dir, root_id, &defers) {
            Some(loaded) => {
                self.session = Some(loaded);
                self.loaded_root = Some(root_id.to_string());
                if self.hold.root_id() == Some(root_id) {
                    self.hold_study = None;
                }
                if self.hold.root_id().is_none() {
                    let mut adopted = file;
                    adopted.set_root(root_id);
                    self.hold = adopted;
                }
                let (day, count, bad) = read_new_today(&root_dir.join("new_today.json"));
                self.today_day = day;
                self.today_count = count;
                self.today_bad = bad;
                self.next_is_new = true;
                self.last_popup = None;
                self.pending_back = None;
                true
            }
            None => {
                self.session = None;
                false
            }
        }
    }

    pub fn tick(&mut self, now: i64, offset: i64) -> Tick {
        self.roll_day(now, offset);
        if let Some(open) = &self.open {
            return Tick::Hold(view_card(open));
        }
        let Some(minute) = local_minute(now, offset) else {
            return Tick::Wait;
        };
        let decision = {
            let Some(loaded) = self.session.as_ref() else {
                return Tick::Wait;
            };
            if let Some(last) = self.last_popup {
                if now < last.saturating_add(loaded.rules.gap_secs.max(0)) {
                    return Tick::Wait;
                }
            }
            let review = loaded.session.pick(session::Unix::new(now), minute).and_then(|picked| {
                loaded.faces.iter().find(|face| {
                    face.deck == picked.deck.as_str()
                        && face.guid == picked.guid.as_str()
                        && face.ord == picked.ord.get()
                }).cloned()
            });
            let places = remaining(
                loaded.rules.start,
                loaded.rules.end,
                loaded.rules.gap_secs,
                now,
                offset,
            )
            .min(
                ceiling(loaded.rules.start, loaded.rules.end, loaded.rules.gap_secs)
                    .saturating_sub(self.today_count),
            );
            let fresh = pick_fresh(&loaded.fresh, minute, places, &self.pending_back, &loaded.rules, now, offset);
            let show_new = match (fresh.is_some(), review.is_some(), places) {
                (false, _, _) => false,
                (true, false, _) => true,
                (true, true, 0) => false,
                (true, true, 1) => true,
                (true, true, _) => self.next_is_new,
            };
            if show_new { fresh.map(|face| (face, true)) } else { review.map(|face| (face, false)) }
        };
        let Some((face, fresh)) = decision else {
            return Tick::Wait;
        };
        if fresh {
            let mate = self.session.as_ref().is_some_and(|loaded| {
                loaded.fresh.iter().any(|item| item.face.guid == face.guid && item.face.ord != face.ord)
            });
            if face.ord == 0 && mate {
                self.pending_back = Some(face.guid.clone());
            } else if face.ord == 1 {
                self.pending_back = None;
            }
            self.today_count = self.today_count.saturating_add(1);
            self.today_day = Some(civil_day(now, offset));
            self.today_bad = false;
            self.next_is_new = false;
            if let Some(loaded) = self.session.as_ref() {
                let _ = write_new_today(&loaded.dir, self.today_day.as_deref().unwrap_or(""), self.today_count);
            }
        } else {
            self.next_is_new = true;
        }
        self.last_popup = Some(now);
        let mut open = OpenCard::from_face(face);
        open.fresh = fresh;
        let card = view_card(&open);
        self.open = Some(open);
        Tick::Open(card)
    }

    fn roll_day(&mut self, now: i64, offset: i64) {
        self.last_popup = popup_after_roll(self.last_popup, self.today_day.as_deref(), now, offset);
        let day = civil_day(now, offset);
        if self.today_day.as_ref().is_some_and(|stored| stored.as_str() > day.as_str()) {
            self.today_bad = true;
            self.today_count = 0;
            self.today_day = None;
            return;
        }
        if self.today_day.as_deref() == Some(day.as_str()) {
            return;
        }
        if self.today_day.is_some() {
            self.today_count = 0;
            self.next_is_new = true;
            self.pending_back = None;
            self.today_day = Some(day.clone());
            if let Some(loaded) = self.session.as_ref() {
                let _ = write_new_today(&loaded.dir, &day, 0);
            }
        }
    }

    pub fn reveal(&mut self) -> Option<Card> {
        let open = self.open.as_mut()?;
        let (prompt, answer) = match &open.body {
            OpenBody::Prompt { prompt, answer } | OpenBody::Answer { prompt, answer } => {
                (prompt.clone(), answer.clone())
            }
            OpenBody::Choice { .. } => return None,
        };
        open.body = OpenBody::Answer {
            prompt: prompt.clone(),
            answer: answer.clone(),
        };
        Some(Card::Answer { prompt, answer })
    }

    pub fn toggle(&mut self, id: &str) -> Option<Card> {
        let open = self.open.as_mut()?;
        let OpenBody::Choice {
            prompt,
            choices,
            picked,
            ..
        } = &mut open.body
        else {
            return None;
        };
        if let Some(at) = picked.iter().position(|have| have == id) {
            picked.remove(at);
        } else {
            picked.push(id.to_string());
        }
        Some(Card::Choice {
            prompt: prompt.clone(),
            choices: choices.clone(),
            picked: picked.clone(),
        })
    }

    pub fn grade(&mut self, grade: Grade, now: i64) -> Save {
        if self.open.is_none() {
            return Save::Held;
        }
        if self.open.as_ref().is_some_and(|open| open.memory_only) {
            return self.retry_shown();
        }
        let (deck, guid, ord) = {
            let Some(open) = self.open.as_ref() else {
                return Save::Held;
            };
            (open.deck.clone(), open.guid.clone(), open.ord)
        };
        let queue = self.hold.phase() == crate::pause::Phase::Draining;
        let saved = {
            let Some(study) = self.study_mut() else {
                return Save::Held;
            };
            study.save_grade(&deck, &guid, ord, grade, now, !queue)
        };
        match saved {
            Save::Done => {
                let next = crate::pause::forget_defer(&self.hold, &guid, ord);
                if next.defers() != self.hold.defers() {
                    self.hold = next;
                    if let Some(dir) = self.hold_dir() {
                        if self.hold.defers().is_empty()
                            && self.hold.phase() == crate::pause::Phase::Running
                        {
                            let _ = crate::pause::delete_if_idle(&dir, &self.hold);
                        } else {
                            let _ = crate::pause::save(&dir, &self.hold);
                        }
                    }
                }
                let ends_queue = queue && self.hold.index() + 1 >= self.hold.set().len();
                if !ends_queue {
                    self.open = None;
                }
                Save::Done
            }
            Save::MemoryOnly => {
                if let Some(open) = self.open.as_mut() {
                    open.memory_only = true;
                }
                Save::MemoryOnly
            }
            Save::Held => Save::Held,
        }
    }

    pub fn commit(&mut self, now: i64) -> Save {
        let grade = {
            let Some(open) = self.open.as_ref() else {
                return Save::Held;
            };
            let OpenBody::Choice {
                correct, picked, ..
            } = &open.body
            else {
                return Save::Held;
            };
            let selected: Vec<&str> = picked.iter().map(String::as_str).collect();
            let correct: Vec<&str> = correct.iter().map(String::as_str).collect();
            retention_popup::grade_choice(&selected, &correct)
        };
        self.grade(grade, now)
    }

    pub fn dismiss(&mut self) {
        self.open = None;
    }

    pub fn corner(&self) -> Corner {
        self.corner
    }

    pub fn set_corner(&mut self, corner: Corner) {
        self.corner = corner;
    }

    pub fn card(&self) -> Option<Card> {
        self.open.as_ref().map(view_card)
    }

    pub fn blocks_corner(&self) -> bool {
        self.hold.blocks_corner()
    }

    pub fn draining(&self) -> bool {
        self.hold.phase() == crate::pause::Phase::Draining
    }

    pub fn tray_face(&self, now: i64, offset: i64) -> crate::tray::Face {
        let library = self
            .hold
            .root_id()
            .unwrap_or(self.loaded_root.as_deref().unwrap_or(""))
            .to_string();
        match self.hold.phase() {
            crate::pause::Phase::Asking => crate::tray::Face::Asking {
                count: self.hold.remaining(),
                library,
            },
            crate::pause::Phase::Running => crate::tray::Face::Running {
                next_in: self.next_in(now, offset),
            },
            crate::pause::Phase::Paused
            | crate::pause::Phase::Draining
            | crate::pause::Phase::Corrupt => crate::tray::Face::Paused,
        }
    }

    pub fn pause_log(&self, unix: i64) -> String {
        let root = self.hold.root_id().unwrap_or("");
        format!(
            "pause root={root} phase={} unix={unix} count={}",
            self.hold.log_phase(),
            self.hold.remaining()
        )
    }

    pub fn on_tick(&mut self, now: i64, offset: i64) -> TickGate {
        if self.hold.blocks_corner() {
            if self.hold.phase() == crate::pause::Phase::Draining {
                return TickGate::Leave;
            }
            self.open = None;
            return TickGate::Close;
        }
        match self.tick(now, offset) {
            Tick::Wait => TickGate::Close,
            Tick::Open(_) | Tick::Hold(_) => TickGate::Show,
        }
    }

    pub fn pause(&mut self, now: i64) -> Act {
        let Some(root) = self.loaded_root.clone() else {
            return Act::idle();
        };
        let mut finished_retry = false;
        if self.open.as_ref().is_some_and(|open| open.memory_only) {
            match self.retry_shown() {
                Save::Done => {
                    if self.gaps_armed {
                        let _ = self.finish_sitting(now);
                    }
                    finished_retry = true;
                }
                Save::MemoryOnly | Save::Held => return Act::idle(),
            }
        }
        let shown = if finished_retry {
            None
        } else {
            self.open.as_ref().map(|open| crate::pause::CardId {
                deck: open.deck.clone(),
                guid: open.guid.clone(),
                ord: open.ord,
            })
        };
        let cards = self.scan();
        let next = crate::pause::on_pause(&self.hold, now, shown, cards, &root);
        let Some(dir) = root_dir(self.data_dir.as_deref(), next.root_id()) else {
            return Act::of(false, finished_retry, false, false);
        };
        if crate::pause::save(&dir, &next).is_err() {
            return Act::of(false, finished_retry, false, false);
        }
        if !matches!(
            self.hold.phase(),
            crate::pause::Phase::Asking | crate::pause::Phase::Draining
        ) {
            self.hold_faces = self
                .session
                .as_ref()
                .map(|loaded| loaded.faces.clone())
                .unwrap_or_default();
        }
        self.hold = next;
        self.open = None;
        Act::of(true, true, false, true)
    }

    pub fn resume(&mut self, now: i64) -> Act {
        let cards = self.resume_cards();
        let next = crate::pause::on_resume(&self.hold, now, &cards);
        let Some(dir) = self.hold_dir().or_else(|| {
            root_dir(self.data_dir.as_deref(), self.loaded_root.as_deref())
        }) else {
            return Act::idle();
        };
        if next.phase() == crate::pause::Phase::Running {
            let (stored, log) = if next.defers().is_empty() {
                (crate::pause::delete_if_idle(&dir, &next).is_ok(), false)
            } else {
                (crate::pause::save(&dir, &next).is_ok(), true)
            };
            if !stored {
                return Act::idle();
            }
            self.hold = next;
            return Act::of(true, true, false, log);
        }
        if crate::pause::save(&dir, &next).is_err() {
            return Act::idle();
        }
        self.hold = next;
        if self.hold.phase() == crate::pause::Phase::Draining {
            if self.open_set_entry() {
                return Act::of(true, false, true, true);
            }
            let finished = self.finish_sitting(now);
            return Act::of(true, finished.close_corner, finished.open_corner, true);
        }
        Act::of(true, true, false, true)
    }

    /// Opens one card from `deck`, or from any deck when `deck` is `None`.
    /// The gap and the library hours do not apply. A card already open stays open.
    pub fn study_now(&mut self, deck: Option<&str>, now: i64, offset: i64) -> bool {
        if self.hold.blocks_corner() {
            return false;
        }
        if self.open.is_some() {
            return true;
        }
        self.roll_day(now, offset);
        let Some((face, fresh, dir, mate)) = self.next_study(deck) else {
            return false;
        };
        if fresh {
            if face.ord == 0 && mate {
                self.pending_back = Some(face.guid.clone());
            } else if face.ord == 1 {
                self.pending_back = None;
            }
            self.today_count = self.today_count.saturating_add(1);
            self.today_day = Some(civil_day(now, offset));
            self.today_bad = false;
            self.next_is_new = false;
            let day = self.today_day.clone().unwrap_or_default();
            let _ = write_new_today(&dir, &day, self.today_count);
        } else {
            self.next_is_new = true;
        }
        self.last_popup = Some(now);
        let mut open = OpenCard::from_face(face);
        open.fresh = fresh;
        self.open = Some(open);
        true
    }

    fn next_study(&self, deck: Option<&str>) -> Option<(Face, bool, PathBuf, bool)> {
        let loaded = self.session.as_ref()?;
        let mut waiting: Option<&Face> = None;
        let mut due: Option<&Face> = None;
        for face in &loaded.faces {
            if deck.is_some_and(|name| face.deck != name) {
                continue;
            }
            let fresh = loaded
                .fresh
                .iter()
                .any(|item| item.face.guid == face.guid && item.face.ord == face.ord);
            if fresh {
                if waiting.is_none() {
                    waiting = Some(face);
                }
            } else {
                due = Some(face);
                break;
            }
        }
        let face = due.or(waiting)?.clone();
        let fresh = loaded
            .fresh
            .iter()
            .any(|item| item.face.guid == face.guid && item.face.ord == face.ord);
        let mate = loaded
            .fresh
            .iter()
            .any(|item| item.face.guid == face.guid && item.face.ord != face.ord);
        Some((face, fresh, loaded.dir.clone(), mate))
    }

    pub fn review_now(&mut self, now: i64) -> Act {
        if self.hold.phase() != crate::pause::Phase::Asking {
            return Act::idle();
        }
        let next = crate::pause::on_yes(&self.hold);
        let Some(dir) = self.hold_dir() else {
            return Act::idle();
        };
        if crate::pause::save(&dir, &next).is_err() {
            return Act::idle();
        }
        self.hold = next;
        if self.open_set_entry() {
            return Act::of(true, false, true, false);
        }
        self.finish_sitting(now)
    }

    pub fn show_tomorrow(&mut self, now: i64) -> Act {
        if self.hold.phase() != crate::pause::Phase::Asking {
            return Act::idle();
        }
        let flags = self.row_flags();
        let (pending, updates) = crate::pause::on_no(&self.hold, now, &flags);
        let Some(dir) = self.hold_dir() else {
            return Act::idle();
        };
        let Some(root_id) = pending.root_id().map(str::to_string) else {
            return Act::idle();
        };
        let Some(data) = self.data_dir.clone() else {
            return Act::idle();
        };
        let disk_updates: Vec<retention_popup::DueUpdate> = updates
            .iter()
            .map(|update| retention_popup::DueUpdate {
                guid: update.guid.clone(),
                ord: update.ord,
                captured_due: update.captured_due,
                new_due: update.new_due,
            })
            .collect();
        let Ok(root) = retention_popup::open_root(&data, &root_id) else {
            return Act::idle();
        };
        if retention_popup::write_due_times(&root, &disk_updates).is_err() {
            return Act::idle();
        }
        self.apply_dues(&updates);
        self.apply_defer_dues(pending.defers());
        let cleared = crate::pause::clear_declined(&pending);
        let (stored, log) = if cleared.defers().is_empty() {
            (crate::pause::delete_if_idle(&dir, &cleared).is_ok(), false)
        } else {
            (crate::pause::save(&dir, &cleared).is_ok(), true)
        };
        if !stored {
            return Act::idle();
        }
        self.hold = cleared;
        self.open = None;
        Act::of(true, true, false, log)
    }

    pub fn advance_queue(&mut self, now: i64) -> Act {
        if self.hold.index() + 1 < self.hold.set().len() {
            let deck = self
                .hold
                .entry()
                .map(|entry| entry.deck.clone())
                .unwrap_or_default();
            self.hold = crate::pause::after_grade(&self.hold, &deck);
            if self.hold.phase() == crate::pause::Phase::Draining && self.open_set_entry() {
                return Act::of(false, false, true, false);
            }
        }
        self.finish_sitting(now)
    }

    fn finish_sitting(&mut self, now: i64) -> Act {
        let pending = self.hold.entry().map(|entry| entry.deck.clone());
        let mut names = self.hold.graded_decks().to_vec();
        if let Some(deck) = &pending {
            if !names.iter().any(|name| name == deck) {
                names.push(deck.clone());
            }
        }
        if !self.gaps_armed {
            self.arm_named(&names, now);
            self.gaps_armed = true;
        }
        if !self.shown_written && !self.write_hold_shown() {
            if let Some(open) = self.open.as_mut() {
                open.memory_only = true;
            }
            return Act::of(false, false, false, false);
        }
        self.shown_written = true;
        if pending.is_some() {
            let deck = pending.unwrap_or_default();
            self.hold = crate::pause::after_grade(&self.hold, &deck);
        } else if self.hold.phase() == crate::pause::Phase::Draining {
            self.hold = crate::pause::end_queue(&self.hold);
        }
        self.gaps_armed = false;
        self.shown_written = false;
        self.open = None;
        let old_dir = self.hold_dir();
        let old_root = self.hold.root_id().map(str::to_string);
        let stored = match &old_dir {
            Some(dir) if self.hold.defers().is_empty() => {
                crate::pause::delete_if_idle(dir, &self.hold).is_ok()
            }
            Some(dir) => crate::pause::save(dir, &self.hold).is_ok(),
            None => false,
        };
        if old_root.as_deref() != self.loaded_root.as_deref() {
            if let (Some(data), Some(id)) = (self.data_dir.clone(), self.loaded_root.clone()) {
                let mut file = crate::pause::load(&data.join("roots").join(&id));
                file.set_root(id);
                self.hold = file;
                self.hold_faces.clear();
                self.hold_study = None;
            }
        }
        Act::of(stored, !self.hold.blocks_corner(), false, false)
    }

    fn open_set_entry(&mut self) -> bool {
        loop {
            if self.hold.phase() != crate::pause::Phase::Draining {
                return false;
            }
            let Some(entry) = self.hold.entry().cloned() else {
                return false;
            };
            let face = self.hold_faces.iter().find(|face| {
                face.deck == entry.deck && face.guid == entry.guid && face.ord == entry.ord
            });
            let Some(face) = face.cloned() else {
                self.hold = crate::pause::skip_entry(&self.hold);
                continue;
            };
            self.open = Some(OpenCard::from_face(face));
            return true;
        }
    }

    fn scan(&self) -> Vec<crate::pause::ScanCard> {
        let Some(loaded) = &self.session else {
            return Vec::new();
        };
        loaded
            .session
            .list()
            .into_iter()
            .map(|card| {
                let has_row = loaded
                    .rows
                    .iter()
                    .any(|row| row.guid == card.guid && row.ord == card.ord);
                crate::pause::ScanCard {
                    deck: card.deck,
                    guid: card.guid,
                    ord: card.ord,
                    due_unix: card.due_unix,
                    has_row,
                }
            })
            .collect()
    }

    fn resume_cards(&self) -> Vec<crate::pause::ScanCard> {
        if !self.hold.cards().is_empty() {
            return self.hold.cards().to_vec();
        }
        if self.hold.root_id() == self.loaded_root.as_deref() {
            return self.scan();
        }
        Vec::new()
    }

    fn apply_defer_dues(&mut self, defers: &[crate::pause::Defer]) {
        if self.hold.root_id() != self.loaded_root.as_deref() {
            return;
        }
        let Some(loaded) = self.session.as_mut() else {
            return;
        };
        for item in defers {
            let Some(deck) = session::DeckName::new(item.deck.clone()) else {
                continue;
            };
            let Some(guid) = session::Guid::new(item.guid.clone()) else {
                continue;
            };
            let Some(ord) = session::CardOrd::new(item.ord) else {
                continue;
            };
            let _ = loaded
                .session
                .set_due_unix(&deck, &guid, ord, session::Unix::new(item.due_unix));
        }
    }

    fn apply_dues(&mut self, updates: &[crate::pause::DueUpdate]) {
        if self.hold.root_id() != self.loaded_root.as_deref() {
            return;
        }
        let entries: Vec<(String, String, i64, i64)> = updates
            .iter()
            .flat_map(|update| {
                self.hold
                    .set()
                    .iter()
                    .filter(|entry| entry.guid == update.guid && entry.ord == update.ord)
                    .map(|entry| {
                        (
                            entry.deck.clone(),
                            update.guid.clone(),
                            update.ord,
                            update.new_due,
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        let Some(loaded) = self.session.as_mut() else {
            return;
        };
        for (deck, guid, ord, due) in entries {
            let Some(deck) = session::DeckName::new(deck) else {
                continue;
            };
            let Some(guid) = session::Guid::new(guid) else {
                continue;
            };
            let Some(ord) = session::CardOrd::new(ord) else {
                continue;
            };
            let _ = loaded
                .session
                .set_due_unix(&deck, &guid, ord, session::Unix::new(due));
        }
    }

    fn hold_dir(&self) -> Option<PathBuf> {
        root_dir(self.data_dir.as_deref(), self.hold.root_id())
    }

    fn retry_shown(&mut self) -> Save {
        let wrote = if self.gaps_armed {
            let ok = self.write_hold_shown();
            if ok {
                self.shown_written = true;
            }
            ok
        } else {
            match self.session.as_ref() {
                Some(loaded) => write_shown(loaded).is_ok(),
                None => return Save::Held,
            }
        };
        if !wrote {
            return Save::MemoryOnly;
        }
        if !self.gaps_armed {
            self.open = None;
        }
        Save::Done
    }

    fn study_mut(&mut self) -> Option<&mut Loaded> {
        if self.draining() && self.hold.root_id() != self.loaded_root.as_deref() {
            self.hold_study.as_mut()
        } else {
            self.session.as_mut()
        }
    }

    fn row_flags(&self) -> Vec<bool> {
        let rows = if self.hold.root_id() == self.loaded_root.as_deref() {
            self.session.as_ref().map(|loaded| &loaded.rows)
        } else {
            self.hold_study.as_ref().map(|loaded| &loaded.rows)
        };
        self.hold
            .set()
            .iter()
            .skip(self.hold.index())
            .map(|entry| {
                rows.is_some_and(|rows| {
                    rows.iter()
                        .any(|row| row.guid == entry.guid && row.ord == entry.ord)
                })
            })
            .collect()
    }

    fn arm_named(&mut self, names: &[String], now: i64) {
        let Some(study) = self.study_mut() else {
            return;
        };
        let decks: Vec<session::DeckName> = names
            .iter()
            .filter_map(|name| session::DeckName::new(name.clone()))
            .collect();
        study
            .session
            .arm_gaps(&decks, session::Unix::new(now));
    }

    fn write_hold_shown(&mut self) -> bool {
        self.study_mut()
            .is_some_and(|study| write_shown(study).is_ok())
    }
}

struct OpenCard {
    deck: String,
    guid: String,
    ord: i64,
    memory_only: bool,
    fresh: bool,
    body: OpenBody,
}

enum OpenBody {
    Prompt {
        prompt: String,
        answer: String,
    },
    Answer {
        prompt: String,
        answer: String,
    },
    Choice {
        prompt: String,
        choices: Vec<(String, String)>,
        correct: Vec<String>,
        picked: Vec<String>,
    },
}

impl OpenCard {
    fn from_face(face: Face) -> Self {
        let body = match face.body {
            FaceBody::Sides { prompt, answer } => OpenBody::Prompt { prompt, answer },
            FaceBody::Choice {
                prompt,
                choices,
                correct,
            } => OpenBody::Choice {
                prompt,
                choices,
                correct,
                picked: Vec::new(),
            },
        };
        Self {
            deck: face.deck,
            guid: face.guid,
            ord: face.ord,
            memory_only: false,
            fresh: false,
            body,
        }
    }
}

#[derive(Clone)]
struct Face {
    deck: String,
    guid: String,
    ord: i64,
    body: FaceBody,
}

#[derive(Clone)]
enum FaceBody {
    Sides {
        prompt: String,
        answer: String,
    },
    Choice {
        prompt: String,
        choices: Vec<(String, String)>,
        correct: Vec<String>,
    },
}

struct Fresh {
    seq: u64,
    window: session::Window,
    face: Face,
}

struct Loaded {
    root: retention_popup::Root,
    dir: PathBuf,
    session: session::Session,
    faces: Vec<Face>,
    fresh: Vec<Fresh>,
    rows: Vec<retention_popup::MemoryRow>,
    decks: Vec<String>,
    rules: RootRules,
}

impl Loaded {
    fn save_grade(
        &mut self,
        deck_name: &str,
        guid_name: &str,
        ord_value: i64,
        grade: Grade,
        now: i64,
        move_gap: bool,
    ) -> Save {
        let previous = self
            .rows
            .iter()
            .find(|row| row.guid == guid_name && row.ord == ord_value)
            .map(memory_state);
        let Ok(scheduled) = retention_popup::schedule(previous, 0, grade, now) else {
            return Save::Held;
        };
        let Some(deck) = session::DeckName::new(deck_name.to_string()) else {
            return Save::Held;
        };
        let Some(guid) = session::Guid::new(guid_name.to_string()) else {
            return Save::Held;
        };
        let Some(ord) = session::CardOrd::new(ord_value) else {
            return Save::Held;
        };
        let has_memory = self
            .rows
            .iter()
            .any(|row| row.guid == guid_name && row.ord == ord_value);
        if !has_memory {
            let due = session::Unix::new(scheduled.due_unix);
            if !self.session.ensure_card(&deck, &guid, ord, due) {
                return Save::Held;
            }
        }
        let applied = self.session.answer(
            &deck,
            &guid,
            ord,
            session::Review {
                grade,
                now: session::Unix::new(now),
                due_unix: session::Unix::new(scheduled.due_unix),
            },
            move_gap,
        );
        if !applied {
            return Save::Held;
        }
        self.fresh
            .retain(|item| !(item.face.guid == guid_name && item.face.ord == ord_value));
        let row = retention_popup::MemoryRow {
            guid: guid_name.to_string(),
            ord: ord_value,
            stability: scheduled.memory.stability,
            difficulty: scheduled.memory.difficulty,
            stability_fast: scheduled.memory.stability_fast,
            due_unix: scheduled.due_unix,
        };
        if retention_popup::write_memory_row(&self.root, &row).is_err() {
            return Save::Held;
        }
        upsert_row(&mut self.rows, row);
        if !move_gap {
            return Save::Done;
        }
        if write_shown(self).is_err() {
            return Save::MemoryOnly;
        }
        Save::Done
    }
}

fn view_card(open: &OpenCard) -> Card {
    match &open.body {
        OpenBody::Prompt { prompt, .. } => Card::Prompt {
            text: prompt.clone(),
        },
        OpenBody::Answer { prompt, answer } => Card::Answer {
            prompt: prompt.clone(),
            answer: answer.clone(),
        },
        OpenBody::Choice {
            prompt,
            choices,
            picked,
            ..
        } => Card::Choice {
            prompt: prompt.clone(),
            choices: choices.clone(),
            picked: picked.clone(),
        },
    }
}

fn memory_state(row: &retention_popup::MemoryRow) -> fsrs::MemoryState {
    fsrs::MemoryState {
        stability: row.stability,
        difficulty: row.difficulty,
        stability_fast: row.stability_fast,
    }
}

fn upsert_row(rows: &mut Vec<retention_popup::MemoryRow>, row: retention_popup::MemoryRow) {
    if let Some(existing) = rows
        .iter_mut()
        .find(|stored| stored.guid == row.guid && stored.ord == row.ord)
    {
        *existing = row;
    } else {
        rows.push(row);
    }
}

fn load_state(
    data_dir: &Path,
    root_id: &str,
    defers: &[crate::pause::Defer],
) -> Option<Loaded> {
    let root = retention_popup::open_root(data_dir, root_id).ok()?;
    let dir = data_dir.join("roots").join(root_id);
    let notes = retention_popup::load_library_notes(&root).ok()?;
    let rows = retention_popup::memory_rows(&root).ok()?;
    let root_text = std::fs::read_to_string(dir.join("root.json")).ok()?;
    let rules = parse_root(&root_text)?;
    let deck_rules = read_decks(&dir.join("decks.json"))?;
    let shown = read_shown(&dir.join("shown.json"))?;
    let built = assemble(&notes, &rows, &rules, &deck_rules, &shown, defers)?;
    Some(Loaded {
        root,
        dir,
        session: built.session,
        faces: built.faces,
        fresh: built.fresh,
        rows,
        decks: built.decks,
        rules,
    })
}

#[derive(Clone, Copy)]
struct RootRules {
    start: i32,
    end: i32,
    gap_secs: i64,
}

fn parse_root(text: &str) -> Option<RootRules> {
    let conn = Connection::open_in_memory().ok()?;
    let (start, end, gap, gap_seconds): (Option<i64>, Option<i64>, Option<i64>, Option<i64>) =
        conn.query_row(
            "SELECT json_extract(?1, '$.start'), json_extract(?1, '$.end'), json_extract(?1, '$.gap'), json_extract(?1, '$.gap_seconds')",
            params![text],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .ok()?;
    Some(RootRules {
        start: i32::try_from(start?).ok()?,
        end: i32::try_from(end?).ok()?,
        gap_secs: gap_seconds.unwrap_or(gap?.saturating_mul(60)),
    })
}

struct DeckRule {
    name: String,
    delivery: DeckDelivery,
}

enum DeckDelivery {
    Inherit,
    Override {
        start: i64,
        end: i64,
        gap_minutes: i64,
    },
}

fn read_decks(path: &Path) -> Option<Vec<DeckRule>> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_decks(&text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Some(Vec::new()),
        Err(_) => None,
    }
}

fn parse_decks(text: &str) -> Option<Vec<DeckRule>> {
    let conn = Connection::open_in_memory().ok()?;
    let mut stmt = conn
        .prepare(
            "SELECT
                json_extract(value, '$.name'),
                json_type(value, '$.delivery'),
                json_extract(value, '$.delivery'),
                json_extract(value, '$.delivery.start'),
                json_extract(value, '$.delivery.end'),
                json_extract(value, '$.delivery.gap')
             FROM json_each(?1)",
        )
        .ok()?;
    let rows = stmt
        .query_map(params![text], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, Option<i64>>(4)?,
                row.get::<_, Option<i64>>(5)?,
            ))
        })
        .ok()?;
    let mut decks = Vec::new();
    for row in rows {
        let (name, kind, raw, start, end, gap) = row.ok()?;
        let name = name.filter(|name| !name.is_empty())?;
        let delivery = match (kind.as_deref(), raw.as_deref(), start, end, gap) {
            (Some("text"), Some("inherit"), _, _, _) => DeckDelivery::Inherit,
            (Some("object"), _, Some(start), Some(end), Some(gap)) => DeckDelivery::Override {
                start,
                end,
                gap_minutes: gap,
            },
            _ => return None,
        };
        decks.push(DeckRule { name, delivery });
    }
    Some(decks)
}

fn read_shown(path: &Path) -> Option<Vec<(String, i64)>> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_shown(&text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Some(Vec::new()),
        Err(_) => None,
    }
}

fn parse_shown(text: &str) -> Option<Vec<(String, i64)>> {
    let conn = Connection::open_in_memory().ok()?;
    let mut stmt = conn
        .prepare(
            "SELECT json_extract(value, '$.deck'), json_extract(value, '$.next_allowed')
             FROM json_each(?1)",
        )
        .ok()?;
    let rows = stmt
        .query_map(params![text], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<i64>>(1)?,
            ))
        })
        .ok()?;
    let mut shown = Vec::new();
    for row in rows {
        let (deck, next_allowed) = row.ok()?;
        shown.push((deck.filter(|deck| !deck.is_empty())?, next_allowed?));
    }
    Some(shown)
}

fn write_shown(loaded: &Loaded) -> std::io::Result<()> {
    let tmp = loaded.dir.join("shown.json.tmp");
    std::fs::write(&tmp, render_shown(loaded))?;
    std::fs::rename(&tmp, loaded.dir.join("shown.json"))
}

fn render_shown(loaded: &Loaded) -> String {
    let mut parts = Vec::new();
    for name in &loaded.decks {
        let next = session::DeckName::new(name.clone())
            .and_then(|deck| loaded.session.next_allowed(&deck))
            .map(|unix| unix.get())
            .unwrap_or(0);
        parts.push(format!(
            r#"{{"deck":{},"next_allowed":{next}}}"#,
            json_string(name)
        ));
    }
    format!("[{}]\n", parts.join(","))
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

struct Assembled {
    session: session::Session,
    faces: Vec<Face>,
    fresh: Vec<Fresh>,
    decks: Vec<String>,
}

fn assemble(
    notes: &[retention_popup::Note],
    rows: &[retention_popup::MemoryRow],
    root: &RootRules,
    deck_rules: &[DeckRule],
    shown: &[(String, i64)],
    defers: &[crate::pause::Defer],
) -> Option<Assembled> {
    let mut names = Vec::new();
    for note in notes {
        let name = note.deck.as_str();
        if !names.iter().any(|have: &String| have == name) {
            names.push(name.to_string());
        }
    }
    names.sort();
    let mut decks = Vec::new();
    let mut faces = Vec::new();
    let mut fresh = Vec::new();
    for name in &names {
        let (window, gap) = rules_for(name, root, deck_rules)?;
        let mut cards = Vec::new();
        for note in notes.iter().filter(|note| note.deck.as_str() == name) {
            for (card, face, is_fresh) in faces_of(note, rows, defers)? {
                if is_fresh {
                    fresh.push(Fresh {
                        seq: note.seq,
                        window,
                        face: face.clone(),
                    });
                } else {
                    cards.push(card);
                }
                faces.push(face);
            }
        }
        let next = shown
            .iter()
            .find(|(deck, _)| deck == name)
            .map(|(_, unix)| *unix)
            .unwrap_or(0);
        decks.push(session::Deck::new(
            session::DeckName::new(name.clone())?,
            window,
            gap,
            session::Unix::new(next),
            cards,
        )?);
    }
    fresh.sort_by_key(|item| (item.seq, item.face.ord));
    Some(Assembled {
        session: session::Session::new(decks)?,
        faces,
        fresh,
        decks: names,
    })
}

fn rules_for(
    name: &str,
    root: &RootRules,
    decks: &[DeckRule],
) -> Option<(session::Window, session::Gap)> {
    let delivery = decks
        .iter()
        .find(|deck| deck.name == name)
        .map(|deck| &deck.delivery);
    match delivery {
        Some(DeckDelivery::Override {
            start,
            end,
            gap_minutes,
        }) => {
            let window =
                session::Window::new(i32::try_from(*start).ok()?, i32::try_from(*end).ok()?)?;
            let gap = session::Gap::from_seconds(gap_minutes.saturating_mul(60))?;
            Some((window, gap))
        }
        Some(DeckDelivery::Inherit) | None => {
            let window = session::Window::new(root.start, root.end)?;
            let gap = session::Gap::from_seconds(root.gap_secs)?;
            Some((window, gap))
        }
    }
}

fn faces_of(
    note: &retention_popup::Note,
    rows: &[retention_popup::MemoryRow],
    defers: &[crate::pause::Defer],
) -> Option<Vec<(session::Card, Face, bool)>> {
    let guid = session::Guid::new(note.guid.as_str())?;
    let deck = note.deck.as_str();
    let guid_str = note.guid.as_str();
    let mut out = Vec::new();
    match &note.body {
        retention_popup::NoteBody::Basic { front, back } => {
            out.push(side(&guid, deck, guid_str, 0, front, back, rows, defers)?);
        }
        retention_popup::NoteBody::Reversed { front, back } => {
            out.push(side(&guid, deck, guid_str, 0, front, back, rows, defers)?);
            out.push(side(&guid, deck, guid_str, 1, back, front, rows, defers)?);
        }
        retention_popup::NoteBody::Cloze { text } => {
            let (prompt, answer) = cloze_sides(text);
            out.push(side(
                &guid, deck, guid_str, 0, &prompt, &answer, rows, defers,
            )?);
        }
        retention_popup::NoteBody::Choice {
            prompt,
            choices,
            correct,
            explain: _,
        } => {
            let ord = session::CardOrd::new(0)?;
            let due = due_of(rows, defers, deck, guid_str, 0).unwrap_or(i64::MAX);
            let card = session::Card::new(guid, ord, session::Unix::new(due));
            out.push((
                card,
                Face {
                    deck: deck.to_string(),
                    guid: guid_str.to_string(),
                    ord: 0,
                    body: FaceBody::Choice {
                        prompt: prompt.clone(),
                        choices: choices
                            .iter()
                            .map(|choice| (choice.id.as_str().to_string(), choice.text.clone()))
                            .collect(),
                        correct: correct.iter().map(|id| id.as_str().to_string()).collect(),
                    },
                },
                due == i64::MAX,
            ));
        }
    }
    Some(out)
}

fn side(
    guid: &session::Guid,
    deck: &str,
    guid_str: &str,
    ord: i64,
    prompt: &str,
    answer: &str,
    rows: &[retention_popup::MemoryRow],
    defers: &[crate::pause::Defer],
) -> Option<(session::Card, Face, bool)> {
    let card_ord = session::CardOrd::new(ord)?;
    let due = due_of(rows, defers, deck, guid_str, ord).unwrap_or(i64::MAX);
    let card = session::Card::new(guid.clone(), card_ord, session::Unix::new(due));
    Some((
        card,
        Face {
            deck: deck.to_string(),
            guid: guid_str.to_string(),
            ord,
            body: FaceBody::Sides {
                prompt: prompt.to_string(),
                answer: answer.to_string(),
            },
        },
        due == i64::MAX,
    ))
}

fn root_dir(data: Option<&Path>, root: Option<&str>) -> Option<PathBuf> {
    Some(data?.join("roots").join(root?))
}

fn due_of(
    rows: &[retention_popup::MemoryRow],
    defers: &[crate::pause::Defer],
    deck: &str,
    guid: &str,
    ord: i64,
) -> Option<i64> {
    if let Some(row) = rows.iter().find(|row| row.guid == guid && row.ord == ord) {
        return Some(row.due_unix);
    }
    defers
        .iter()
        .find(|item| item.deck == deck && item.guid == guid && item.ord == ord)
        .map(|item| item.due_unix)
}

fn cloze_sides(text: &str) -> (String, String) {
    let mut prompt = String::new();
    let mut answer = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{c") {
        prompt.push_str(&rest[..start]);
        answer.push_str(&rest[..start]);
        let after = &rest[start + 3..];
        let Some(split_at) = after.find(|ch: char| !ch.is_ascii_digit()) else {
            prompt.push_str(&rest[start..]);
            answer.push_str(&rest[start..]);
            break;
        };
        if split_at == 0 || !after[split_at..].starts_with("::") {
            prompt.push_str("{{c");
            answer.push_str("{{c");
            rest = &rest[start + 3..];
            continue;
        }
        let inner_at = split_at + 2;
        let Some(end) = after[inner_at..].find("}}") else {
            prompt.push_str(&rest[start..]);
            answer.push_str(&rest[start..]);
            break;
        };
        let inner = &after[inner_at..inner_at + end];
        let revealed = inner
            .split_once("::")
            .map(|(answer, _)| answer)
            .unwrap_or(inner);
        prompt.push_str("[...]");
        answer.push_str(revealed);
        rest = &after[inner_at + end + 2..];
    }
    prompt.push_str(rest);
    answer.push_str(rest);
    (prompt, answer)
}

fn ceiling(start_minute: i32, end_minute: i32, gap_secs: i64) -> u32 {
    if gap_secs <= 0 {
        return 0;
    }
    let start = i64::from(start_minute) * 60;
    let end = i64::from(end_minute) * 60;
    let mut count = 0u32;
    let mut k = 0i64;
    loop {
        let t = start.saturating_add(k.saturating_mul(gap_secs));
        if t >= end || k > 100_000 {
            break;
        }
        count += 1;
        k += 1;
    }
    count
}

fn remaining(start_minute: i32, end_minute: i32, gap_secs: i64, now: i64, offset: i64) -> u32 {
    if gap_secs <= 0 {
        return 0;
    }
    let start = i64::from(start_minute) * 60;
    let end = i64::from(end_minute) * 60;
    let now_sec = (now + offset).rem_euclid(86_400);
    let mut count = 0u32;
    let mut k = 0i64;
    loop {
        let t = start.saturating_add(k.saturating_mul(gap_secs));
        if t >= end || k > 100_000 {
            break;
        }
        if t >= now_sec {
            count += 1;
        }
        k += 1;
    }
    count
}

fn waiting_cards(fresh: &[Fresh], rules: &RootRules) -> u32 {
    fresh
        .iter()
        .filter(|item| windows_overlap(rules.start, rules.end, item.window))
        .count() as u32
}

fn windows_overlap(start: i32, end: i32, window: session::Window) -> bool {
    let Some(library) = session::Window::new(start, end) else {
        return false;
    };
    library.start() < window.end() && window.start() < library.end()
}

impl Review {
    fn next_in(&self, now: i64, offset: i64) -> Option<i64> {
        let open_at = self.next_open_unix(now, offset)?;
        (open_at > now).then_some(open_at.saturating_sub(now))
    }

    fn next_open_unix(&self, now: i64, offset: i64) -> Option<i64> {
        let loaded = self.session.as_ref()?;
        let floor = gap_floor(
            now,
            offset,
            self.last_popup,
            self.today_day.as_deref(),
            loaded.rules.gap_secs,
        );
        let review_at = loaded
            .session
            .earliest_review(session::Unix::new(floor), offset)
            .map(|unix| unix.get());
        let fresh_at = self.earliest_fresh(loaded, floor, offset);
        review_at.into_iter().chain(fresh_at).min()
    }

    fn earliest_fresh(&self, loaded: &Loaded, not_before: i64, offset: i64) -> Option<i64> {
        let rules = &loaded.rules;
        if rules.gap_secs <= 0 {
            return None;
        }
        let library = session::Window::new(rules.start, rules.end)?;
        let cap = ceiling(rules.start, rules.end, rules.gap_secs);
        if cap == 0 {
            return None;
        }
        let mut best: Option<i64> = None;
        for item in &loaded.fresh {
            let Some(at) = self.fresh_open_at(loaded, library, cap, item, not_before, offset) else {
                continue;
            };
            best = Some(best.map_or(at, |have| have.min(at)));
        }
        best
    }

    fn fresh_open_at(
        &self,
        loaded: &Loaded,
        library: session::Window,
        cap: u32,
        item: &Fresh,
        not_before: i64,
        offset: i64,
    ) -> Option<i64> {
        let first = overlap_at(not_before, offset, library, item.window)?;
        match self.fresh_room(loaded, cap, item, first, offset) {
            None => return None,
            Some(true) => return Some(first),
            Some(false) => {}
        }
        let next_day = next_midnight(first, offset);
        if next_day <= not_before {
            return None;
        }
        let second = overlap_at(next_day, offset, library, item.window)?;
        self.fresh_room(loaded, cap, item, second, offset)
            .unwrap_or(false)
            .then_some(second)
    }

    fn fresh_room(
        &self,
        loaded: &Loaded,
        cap: u32,
        item: &Fresh,
        at: i64,
        offset: i64,
    ) -> Option<bool> {
        let pending = pending_on(at, offset, self.today_day.as_deref(), &self.pending_back);
        let needed = places_needed(item, &loaded.fresh, pending)?;
        let count = shown_count(at, offset, self.today_day.as_deref(), self.today_count);
        let left = remaining(
            loaded.rules.start,
            loaded.rules.end,
            loaded.rules.gap_secs,
            at,
            offset,
        );
        let places = left.min(cap.saturating_sub(count));
        let ready = if needed >= 2 {
            places >= 2 && left >= 2
        } else {
            places >= 1
        };
        Some(ready)
    }
}

fn gap_floor(
    now: i64,
    offset: i64,
    last_popup: Option<i64>,
    today_day: Option<&str>,
    gap_secs: i64,
) -> i64 {
    let Some(last) = popup_after_roll(last_popup, today_day, now, offset) else {
        return now;
    };
    let gap_end = last.saturating_add(gap_secs.max(0));
    if popup_after_roll(Some(last), today_day, gap_end, offset).is_some() {
        return now.max(gap_end);
    }
    let drop = today_day.and_then(|stored| midnight_after(stored, offset));
    now.max(drop.unwrap_or(gap_end))
}

fn popup_after_roll(
    last_popup: Option<i64>,
    today_day: Option<&str>,
    now: i64,
    offset: i64,
) -> Option<i64> {
    let day = civil_day(now, offset);
    if today_day.is_some_and(|stored| stored > day.as_str()) {
        return last_popup;
    }
    if today_day == Some(day.as_str()) {
        return last_popup;
    }
    if today_day.is_some() {
        return None;
    }
    last_popup
}

fn midnight_after(day: &str, offset: i64) -> Option<i64> {
    let (year, month, day_of_month) = parse_civil_day(day)?;
    let next = days_from_civil(year, month, day_of_month).saturating_add(1);
    Some(next.saturating_mul(86_400).saturating_sub(offset))
}

fn overlap_at(
    unix: i64,
    offset: i64,
    library: session::Window,
    card: session::Window,
) -> Option<i64> {
    let start = library.start().max(card.start());
    let end = library.end().min(card.end());
    let window = session::Window::new(start, end)?;
    Some(window.earliest_in_window(unix, offset))
}

fn places_needed(item: &Fresh, fresh: &[Fresh], pending: Option<&str>) -> Option<u32> {
    let has_mate = fresh
        .iter()
        .any(|other| other.face.guid == item.face.guid && other.face.ord != item.face.ord);
    if item.face.ord == 1 && has_mate {
        return (pending == Some(item.face.guid.as_str())).then_some(1);
    }
    if item.face.ord == 0 && has_mate {
        Some(2)
    } else {
        Some(1)
    }
}

fn shown_count(now: i64, offset: i64, today_day: Option<&str>, today_count: u32) -> u32 {
    match today_day {
        Some(stored) if stored == civil_day(now, offset) => today_count,
        Some(_) => 0,
        None => today_count,
    }
}

fn pending_on<'a>(
    now: i64,
    offset: i64,
    today_day: Option<&str>,
    pending: &'a Option<String>,
) -> Option<&'a str> {
    let pending = pending.as_deref()?;
    match today_day {
        Some(stored) if stored < civil_day(now, offset).as_str() => None,
        _ => Some(pending),
    }
}

fn next_midnight(unix: i64, offset: i64) -> i64 {
    let day = 86_400i64;
    let local = unix.saturating_add(offset);
    let sec = local.rem_euclid(day);
    local
        .saturating_sub(sec)
        .saturating_add(day)
        .saturating_sub(offset)
}

fn pick_fresh(
    fresh: &[Fresh],
    minute: session::Minute,
    places: u32,
    pending: &Option<String>,
    rules: &RootRules,
    now: i64,
    offset: i64,
) -> Option<Face> {
    if places == 0 {
        return None;
    }
    let library_open = session::Window::new(rules.start, rules.end)
        .is_some_and(|window| window.contains(minute));
    if !library_open {
        return None;
    }
    if let Some(guid) = pending {
        if let Some(item) = fresh.iter().find(|item| {
            item.face.guid == *guid && item.face.ord == 1 && item.window.contains(minute)
        }) {
            return Some(item.face.clone());
        }
    }
    let mut index = 0;
    while index < fresh.len() {
        let item = &fresh[index];
        if !item.window.contains(minute) {
            index += 1;
            continue;
        }
        let has_mate = fresh.iter().any(|other| {
            other.face.guid == item.face.guid && other.face.ord != item.face.ord
        });
        if item.face.ord == 0 && has_mate {
            let two = places >= 2
                && remaining(rules.start, rules.end, rules.gap_secs, now, offset) >= 2;
            if !two {
                let guid = item.face.guid.clone();
                index += 1;
                while index < fresh.len() && fresh[index].face.guid == guid {
                    index += 1;
                }
                continue;
            }
            return Some(item.face.clone());
        }
        if item.face.ord == 1 && has_mate {
            index += 1;
            continue;
        }
        return Some(item.face.clone());
    }
    None
}

fn read_new_today(path: &Path) -> (Option<String>, u32, bool) {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return (None, 0, false),
        Err(_) => return (None, 0, true),
    };
    let conn = Connection::open_in_memory().ok();
    let Some(conn) = conn else {
        return (None, 0, true);
    };
    let parsed: Result<(Option<String>, Option<i64>), _> = conn.query_row(
        "SELECT json_extract(?1, '$.day'), json_extract(?1, '$.count')",
        params![text],
        |row| Ok((row.get(0)?, row.get(1)?)),
    );
    let Ok((Some(day), Some(count))) = parsed else {
        return (None, 0, true);
    };
    if count < 0 || !day_text(&day) {
        return (None, 0, true);
    }
    (Some(day), count as u32, false)
}

fn day_text(day: &str) -> bool {
    let bytes = day.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes.iter().enumerate().all(|(index, byte)| {
            index == 4 || index == 7 || byte.is_ascii_digit()
        })
}

fn write_new_today(dir: &Path, day: &str, count: u32) -> std::io::Result<()> {
    let tmp = dir.join("new_today.json.tmp");
    std::fs::write(&tmp, format!("{{\"day\":{day_json},\"count\":{count}}}\n", day_json = json_string(day)))?;
    std::fs::rename(&tmp, dir.join("new_today.json"))
}

fn civil_day(unix: i64, offset: i64) -> String {
    let days = (unix + offset).div_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    (year as i32, month as u32, day as u32)
}

fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let mut year = i64::from(year);
    let month = i64::from(month);
    let day = i64::from(day);
    if month <= 2 {
        year -= 1;
    }
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146097 + day_of_era - 719468
}

fn parse_civil_day(day: &str) -> Option<(i32, u32, u32)> {
    if !day_text(day) {
        return None;
    }
    Some((
        day[0..4].parse().ok()?,
        day[5..7].parse().ok()?,
        day[8..10].parse().ok()?,
    ))
}

pub(crate) fn local_minute(unix: i64, offset: i64) -> Option<session::Minute> {
    let minute = (unix + offset).rem_euclid(86_400) / 60;
    session::Minute::new(i32::try_from(minute).ok()?)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    const NOW: i64 = 1_700_000_000;
    const ROOT_SECONDS: &str = r#"{"start":0,"end":1440,"gap":1,"gap_seconds":5}"#;

    #[test]
    fn choose_root_uses_the_only_directory_and_keeps_a_request() {
        let dir = scratch();
        std::fs::create_dir_all(dir.join("roots/only")).unwrap();
        std::fs::write(dir.join("roots/skip.txt"), "not a root").unwrap();
        assert_eq!(Review::choose_root(&dir, None).as_deref(), Some("only"));
        std::fs::create_dir_all(dir.join("roots/other")).unwrap();
        assert_eq!(Review::choose_root(&dir, None), None);
        assert_eq!(
            Review::choose_root(&dir, Some("kept")).as_deref(),
            Some("kept")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn study_now_opens_during_the_gap() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert_open_prompt(&mut review, NOW, "hablar");
        review.dismiss();
        assert!(matches!(review.tick(NOW, 0), Tick::Wait));
        assert!(review.study_now(Some("Spanish::Verbs"), NOW, 0));
        match review.card() {
            Some(Card::Prompt { text }) => assert_eq!(text, "hablar"),
            other => panic!("{other:?}"),
        }
        review.dismiss();
        assert!(!review.study_now(Some("missing"), NOW, 0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tick_opens_hablar_holds_and_then_waits_out_the_gap() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert!(
            retention_popup::memory_rows(&retention_popup::open_root(&dir, "fixture").unwrap())
                .unwrap()
                .is_empty()
        );
        assert_open_prompt(&mut review, 0, "hablar");
        review.dismiss();
        assert_open_prompt(&mut review, NOW, "hablar");
        assert_hold_prompt(&mut review, NOW, "hablar");
        assert_eq!(review.grade(Grade::Again, NOW), Save::Done);
        assert!(matches!(review.tick(NOW + 4, 0), Tick::Wait));
        assert_eq!(shown(&dir, "fixture"), NOW + 5);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn override_gap_is_minutes_and_inherit_uses_root_seconds() {
        let decks = r#"[{"name":"Spanish::Verbs","delivery":{"start":100,"end":200,"gap":2}}]"#;
        let overridden = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            Some(decks),
        );
        let mut review = Review::new();
        assert!(review.load(&overridden, "fixture"));
        assert!(matches!(review.tick(0, 0), Tick::Wait));
        assert_open_prompt(&mut review, 100 * 60, "hablar");
        assert_eq!(review.grade(Grade::Good, 50), Save::Done);
        assert_eq!(shown(&overridden, "fixture"), 170);

        let inherited = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        let mut review = Review::new();
        assert!(review.load(&inherited, "fixture"));
        assert_open_prompt(&mut review, 50, "hablar");
        assert_eq!(review.grade(Grade::Good, 50), Save::Done);
        assert_eq!(shown(&inherited, "fixture"), 55);
        let _ = std::fs::remove_dir_all(overridden);
        let _ = std::fs::remove_dir_all(inherited);
    }

    #[test]
    fn tray_counts_the_root_gap_after_the_card_closes() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert!(matches!(review.tick(NOW, 0), Tick::Open(_)));
        review.dismiss();
        assert_eq!(
            review.tray_face(NOW, 0),
            crate::tray::Face::Running { next_in: Some(5) }
        );
        assert!(matches!(review.tick(NOW + 4, 0), Tick::Wait));
        assert_eq!(
            review.tray_face(NOW + 4, 0),
            crate::tray::Face::Running { next_in: Some(1) }
        );
        assert_eq!(
            review.tray_face(NOW + 5, 0),
            crate::tray::Face::Running { next_in: None }
        );
        assert!(matches!(review.tick(NOW + 5, 0), Tick::Open(_)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tray_counts_the_gap_while_the_card_stays_open() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert!(matches!(review.tick(NOW, 0), Tick::Open(_)));
        assert_eq!(
            review.tray_face(NOW + 1, 0),
            crate::tray::Face::Running { next_in: Some(4) }
        );
        assert!(matches!(review.tick(NOW + 1, 0), Tick::Hold(_)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tray_counts_down_to_the_deck_window() {
        let decks = r#"[{"name":"Spanish::Verbs","delivery":{"start":100,"end":200,"gap":2}}]"#;
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            Some(decks),
        );
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert!(matches!(review.tick(0, 0), Tick::Wait));
        assert_eq!(
            review.tray_face(0, 0),
            crate::tray::Face::Running {
                next_in: Some(100 * 60)
            }
        );
        assert_eq!(
            review.tray_face(100 * 60 - 1, 0),
            crate::tray::Face::Running { next_in: Some(1) }
        );
        assert_eq!(
            review.tray_face(100 * 60, 0),
            crate::tray::Face::Running { next_in: None }
        );
        assert!(matches!(review.tick(100 * 60, 0), Tick::Open(_)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reveal_reads_the_cloze_answer() {
        let notes = "\
#separator:Tab
#html:false
#notetype:Cloze
#deck:Words
#columns:Text\tguid
#guid column:2
The {{c1::capital::city}} is {{c2::Paris}}.\tclozeGuid01
";
        let dir = import("fixture", notes, ROOT_SECONDS, None);
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert_open_prompt(&mut review, NOW, "The [...] is [...].");
        match review.reveal() {
            Some(Card::Answer { prompt, answer }) => {
                assert_eq!(prompt, "The [...] is [...].");
                assert_eq!(answer, "The capital is Paris.");
            }
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn grade_again_persists_the_scheduled_memory_row() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert_open_prompt(&mut review, NOW, "hablar");
        let scheduled = retention_popup::schedule(None, 0, Grade::Again, NOW).unwrap();
        assert_eq!(review.grade(Grade::Again, NOW), Save::Done);
        let root = retention_popup::open_root(&dir, "fixture").unwrap();
        let rows = retention_popup::memory_rows(&root).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].guid, "abc123XYZ0");
        assert_eq!(rows[0].ord, 0);
        assert_eq!(rows[0].due_unix, scheduled.due_unix);
        assert_eq!(rows[0].stability, scheduled.memory.stability);
        assert_eq!(rows[0].difficulty, scheduled.memory.difficulty);
        assert_eq!(rows[0].stability_fast, scheduled.memory.stability_fast);
        assert_eq!(shown(&dir, "fixture"), NOW + 5);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn commit_stores_good_for_both_correct_ids_and_again_for_one() {
        let notes = include_str!("../fixtures/choice.txt");
        let good_dir = import("fixture", notes, ROOT_SECONDS, None);
        let mut review = Review::new();
        assert!(review.load(&good_dir, "fixture"));
        assert_choice_prompt(&mut review, NOW);
        assert!(review.toggle("again").is_some());
        assert!(review.toggle("good").is_some());
        let now = NOW;
        assert_eq!(review.commit(now), Save::Done);
        assert_due(&good_dir, "gradeGuid01", Grade::Good, now);

        let again_dir = import("fixture", notes, ROOT_SECONDS, None);
        let mut review = Review::new();
        assert!(review.load(&again_dir, "fixture"));
        assert_choice_prompt(&mut review, now);
        assert!(review.toggle("again").is_some());
        assert_eq!(review.commit(now), Save::Done);
        assert_due(&again_dir, "gradeGuid01", Grade::Again, now);
        let _ = std::fs::remove_dir_all(good_dir);
        let _ = std::fs::remove_dir_all(again_dir);
    }

    #[test]
    fn corner_starts_top_right_and_survives_load() {
        let mut review = Review::new();
        assert_eq!(review.corner(), Corner::TopRight);
        assert!(matches!(review.tick(NOW, 0), Tick::Wait));
        review.set_corner(Corner::BottomLeft);
        assert_eq!(review.corner(), Corner::BottomLeft);
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        assert!(review.load(&dir, "fixture"));
        assert_eq!(review.corner(), Corner::BottomLeft);
        assert_open_prompt(&mut review, NOW, "hablar");
        assert!(!review.load(&dir, ""));
        assert_eq!(review.corner(), Corner::BottomLeft);
        assert_hold_prompt(&mut review, NOW, "hablar");
        assert_eq!(review.grade(Grade::Again, NOW), Save::Held);
        let root = retention_popup::open_root(&dir, "fixture").unwrap();
        assert!(retention_popup::memory_rows(&root).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dismiss_clears_the_open_card() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert_open_prompt(&mut review, NOW, "hablar");
        assert_hold_prompt(&mut review, NOW, "hablar");
        review.dismiss();
        assert!(matches!(review.tick(NOW, 0), Tick::Wait));
        assert_open_prompt(&mut review, NOW + 5, "hablar");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn memory_only_retries_shown_without_changing_the_due_instant() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert_open_prompt(&mut review, NOW, "hablar");
        let shown_path = dir.join("roots/fixture/shown.json");
        std::fs::create_dir(&shown_path).unwrap();
        assert_eq!(review.grade(Grade::Again, NOW), Save::MemoryOnly);
        let scheduled = retention_popup::schedule(None, 0, Grade::Again, NOW).unwrap();
        let root = retention_popup::open_root(&dir, "fixture").unwrap();
        let rows = retention_popup::memory_rows(&root).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].due_unix, scheduled.due_unix);
        assert_hold_prompt(&mut review, NOW, "hablar");
        std::fs::remove_dir(&shown_path).unwrap();
        assert_eq!(review.grade(Grade::Again, NOW + 9), Save::Done);
        let rows = retention_popup::memory_rows(&root).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].due_unix, scheduled.due_unix);
        assert_eq!(shown(&dir, "fixture"), NOW + 5);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reversed_card_shows_the_back_after_the_front() {
        let notes = "\
#separator:Tab
#html:false
#notetype:Basic (and reversed card)
#deck:Words
#columns:Front\tBack\tguid
#guid column:3
front\tback\trevGuid0001
";
        let dir = import(
            "fixture",
            notes,
            r#"{"start":0,"end":1440,"gap":1,"gap_seconds":1}"#,
            None,
        );
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert_open_prompt(&mut review, NOW, "front");
        assert_eq!(review.grade(Grade::Again, NOW), Save::Done);
        assert_open_prompt(&mut review, NOW + 1, "back");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn nine_to_six_at_forty_five_minutes_fits_twelve_starts() {
        assert_eq!(ceiling(540, 1080, 45 * 60), 12);
    }

    #[test]
    fn the_cap_uses_gap_seconds_rather_than_the_minute_field() {
        let notes = "\
#separator:Tab
#html:false
#notetype:Basic
#deck:Words
#columns:Front\tBack\tguid
#guid column:3
one\ta\toneGuid00000001
two\tb\ttwoGuid00000001
";
        let dir = import(
            "fixture",
            notes,
            r#"{"start":0,"end":1440,"gap":45,"gap_seconds":5}"#,
            None,
        );
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert!(matches!(review.tick(NOW, 0), Tick::Open(_)));
        review.dismiss();
        assert!(matches!(review.tick(NOW + 4, 0), Tick::Wait));
        assert!(matches!(review.tick(NOW + 5, 0), Tick::Open(_)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missed_day_resets_the_count() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert!(matches!(review.tick(NOW, 0), Tick::Open(_)));
        review.dismiss();
        assert_eq!(review.today(NOW, 0).count, 1);
        assert!(matches!(review.tick(NOW + 86_400, 0), Tick::Open(_)));
        assert_eq!(review.today(NOW, 0).count, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dismiss_counts_and_the_same_card_opens_again_under_the_cap() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert_open_prompt(&mut review, NOW, "hablar");
        review.dismiss();
        assert_eq!(review.today(NOW, 0).count, 1);
        let root = retention_popup::open_root(&dir, "fixture").unwrap();
        assert!(retention_popup::memory_rows(&root).unwrap().is_empty());
        let mut again = Review::new();
        assert!(again.load(&dir, "fixture"));
        assert_open_prompt(&mut again, NOW, "hablar");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_first_popup_is_new_and_the_second_is_the_due_review() {
        let notes = "\
#separator:Tab
#html:false
#notetype:Basic
#deck:Words
#columns:Front\tBack\tguid
#guid column:3
fresh\tnew\tfreshGuid000001
due\told\tdueGuid00000001
";
        let dir = import("fixture", notes, ROOT_SECONDS, None);
        let root = retention_popup::open_root(&dir, "fixture").unwrap();
        retention_popup::write_memory_row(
            &root,
            &retention_popup::MemoryRow {
                guid: "dueGuid00000001".into(),
                ord: 0,
                stability: 4.0,
                difficulty: 5.0,
                stability_fast: 4.0,
                due_unix: NOW,
            },
        )
        .unwrap();
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert_open_prompt(&mut review, NOW, "fresh");
        assert_eq!(review.grade(Grade::Good, NOW), Save::Done);
        assert_open_prompt(&mut review, NOW + 5, "due");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_reversed_pair_that_cannot_take_two_places_does_not_block_the_next_note() {
        let notes = "\
#separator:Tab
#html:false
#notetype:Basic (and reversed card)
#deck:Words
#columns:Front\tBack\tguid
#guid column:3
front\tback\trevGuid0001
";
        let dir = import(
            "fixture",
            notes,
            r#"{"start":540,"end":541,"gap":45}"#,
            None,
        );
        let root = retention_popup::open_root(&dir, "fixture").unwrap();
        retention_popup::import_text(
            &root,
            "\
#separator:Tab
#html:false
#notetype:Basic
#deck:Words
#columns:Front\tBack\tguid
#guid column:3
only\tback\tonlyGuid0001
",
        )
        .unwrap();
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        let offset = 32_400 - (NOW.rem_euclid(86_400));
        assert_open_prompt_at(&mut review, NOW, offset, "only");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_gap_seconds_waits_one_minute_and_ignores_another_deck() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            r#"{"start":0,"end":1440,"gap":1}"#,
            None,
        );
        std::fs::write(
            dir.join("roots/fixture/shown.json"),
            r#"[{"deck":"Other","next_allowed":9999999999}]"#,
        )
        .unwrap();
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert_open_prompt(&mut review, 50, "hablar");
        assert_eq!(review.grade(Grade::Good, 50), Save::Done);
        assert_eq!(shown(&dir, "fixture"), 110);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pause_hides_the_corner_until_resume_builds_the_set() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        remember(&dir, "fixture", "abc123XYZ0", 0);
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert_open_prompt(&mut review, NOW, "hablar");
        let act = review.pause(NOW);
        assert!(act.saved);
        assert!(review.blocks_corner());
        assert!(review.card().is_none());
        assert!(matches!(review.on_tick(NOW + 5, 0), TickGate::Close));
        let resumed = review.resume(NOW + 5);
        assert!(resumed.saved);
        assert_eq!(review.hold.phase(), crate::pause::Phase::Asking);
        assert_eq!(review.hold.remaining(), 1);
        assert!(matches!(review.on_tick(NOW + 5, 0), TickGate::Close));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn decline_moves_the_in_memory_due_and_a_skipped_row_stays() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        let root = retention_popup::open_root(&dir, "fixture").unwrap();
        retention_popup::write_memory_row(
            &root,
            &retention_popup::MemoryRow {
                guid: "abc123XYZ0".into(),
                ord: 0,
                stability: 1.0,
                difficulty: 2.0,
                stability_fast: 1.0,
                due_unix: NOW - 10,
            },
        )
        .unwrap();
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        let act = review.pause(NOW - 20);
        assert!(act.saved);
        assert!(review.resume(NOW).saved);
        assert_eq!(review.hold.phase(), crate::pause::Phase::Asking);
        let mismatch = retention_popup::write_due_times(
            &root,
            &[retention_popup::DueUpdate {
                guid: "abc123XYZ0".into(),
                ord: 0,
                captured_due: 1,
                new_due: 9,
                }],
        );
        assert!(mismatch.is_ok());
        let rows = retention_popup::memory_rows(&root).unwrap();
        assert_eq!(rows[0].due_unix, NOW - 10);
        assert_eq!(rows[0].stability, 1.0);
        assert!(review.show_tomorrow(NOW).saved);
        assert!(!review.blocks_corner());
        let rows = retention_popup::memory_rows(&root).unwrap();
        assert_eq!(rows[0].due_unix, NOW + 86_400);
        assert_eq!(rows[0].stability, 1.0);
        assert!(matches!(review.on_tick(NOW, 0), TickGate::Close));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn failed_decline_leaves_the_question_up() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        remember(&dir, "fixture", "abc123XYZ0", 0);
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert!(matches!(review.tick(NOW, 0), Tick::Open(_)));
        assert!(review.pause(-1).saved);
        assert!(review.resume(NOW).saved);
        let root_dir = dir.join("roots/fixture");
        let memory = root_dir.join("memory.sqlite");
        if memory.exists() {
            std::fs::remove_file(&memory).unwrap();
        }
        std::fs::create_dir(&memory).unwrap();
        assert!(!review.show_tomorrow(NOW).saved);
        assert_eq!(review.hold.phase(), crate::pause::Phase::Asking);
        std::fs::remove_dir(&memory).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn yes_reviews_back_to_back_and_writes_the_gap_once() {
        let notes = "\
#separator:Tab
#html:false
#notetype:Basic (and reversed card)
#deck:Words
#columns:Front\tBack\tguid
#guid column:3
front\tback\trevGuid0001
";
        let dir = import("fixture", notes, ROOT_SECONDS, None);
        remember(&dir, "fixture", "revGuid0001", 0);
        remember(&dir, "fixture", "revGuid0001", 1);
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert!(matches!(review.tick(NOW, 0), Tick::Open(_)));
        assert!(review.pause(-1).saved);
        assert!(review.resume(NOW).saved);
        assert_eq!(review.hold.remaining(), 2);
        let started = review.review_now(NOW);
        assert!(started.open_corner);
        assert!(matches!(review.on_tick(NOW, 0), TickGate::Leave));
        assert_eq!(review.grade(Grade::Good, NOW), Save::Done);
        let next = review.advance_queue(NOW);
        assert!(next.open_corner);
        assert_eq!(shown_or_zero(&dir, "fixture"), 0);
        let root = retention_popup::open_root(&dir, "fixture").unwrap();
        let rows = retention_popup::memory_rows(&root).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|row| row.ord == 0));
        assert_eq!(review.grade(Grade::Good, NOW), Save::Done);
        let done = review.advance_queue(NOW);
        assert!(done.close_corner);
        assert!(!review.blocks_corner());
        assert_eq!(shown(&dir, "fixture"), NOW + 5);
        let root = retention_popup::open_root(&dir, "fixture").unwrap();
        assert_eq!(retention_popup::memory_rows(&root).unwrap().len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn continue_finishes_the_sitting() {
        let dir = import("fixture", include_str!("../fixtures/choice.txt"), ROOT_SECONDS, None);
        remember(&dir, "fixture", "gradeGuid01", 0);
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert!(matches!(review.tick(NOW, 0), Tick::Open(_)));
        assert!(review.pause(-1).saved);
        assert!(review.resume(NOW).saved);
        assert!(review.review_now(NOW).open_corner);
        assert!(review.toggle("again").is_some());
        assert!(review.toggle("good").is_some());
        assert_eq!(review.commit(NOW), Save::Done);
        let done = review.advance_queue(NOW);
        assert!(done.close_corner);
        assert!(!review.blocks_corner());
        assert_eq!(shown(&dir, "fixture"), NOW + 5);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn failed_gap_write_keeps_the_sitting_until_retry() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        remember(&dir, "fixture", "abc123XYZ0", 0);
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert!(matches!(review.tick(NOW, 0), Tick::Open(_)));
        assert!(review.pause(-1).saved);
        assert!(review.resume(NOW).saved);
        assert!(review.review_now(NOW).open_corner);
        assert_eq!(review.grade(Grade::Good, NOW), Save::Done);
        let shown_path = dir.join("roots/fixture/shown.json");
        std::fs::create_dir(&shown_path).unwrap();
        let stalled = review.advance_queue(NOW);
        assert!(!stalled.close_corner);
        assert!(review.blocks_corner());
        assert_eq!(review.hold.phase(), crate::pause::Phase::Draining);
        assert!(review.card().is_some());
        std::fs::remove_dir(&shown_path).unwrap();
        assert_eq!(review.grade(Grade::Easy, NOW + 9), Save::Done);
        let done = review.advance_queue(NOW + 9);
        assert!(done.close_corner);
        assert!(!review.blocks_corner());
        assert_eq!(shown(&dir, "fixture"), NOW + 5);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn grade_writes_the_paused_library() {
        let dir = scratch();
        let first = retention_popup::open_root(&dir, "fixture").unwrap();
        retention_popup::import_text(&first, include_str!("../fixtures/basic.txt")).unwrap();
        std::fs::write(dir.join("roots/fixture/root.json"), ROOT_SECONDS).unwrap();
        remember(&dir, "fixture", "abc123XYZ0", 0);
        let second = retention_popup::open_root(&dir, "other").unwrap();
        retention_popup::import_text(&second, include_str!("../fixtures/basic.txt")).unwrap();
        std::fs::write(dir.join("roots/other/root.json"), ROOT_SECONDS).unwrap();
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert!(review.pause(-1).saved);
        assert!(review.resume(NOW).saved);
        assert!(review.review_now(NOW).open_corner);
        assert!(review.load(&dir, "other"));
        assert_eq!(review.grade(Grade::Good, NOW), Save::Done);
        let paused = retention_popup::open_root(&dir, "fixture").unwrap();
        let elsewhere = retention_popup::open_root(&dir, "other").unwrap();
        assert_eq!(retention_popup::memory_rows(&paused).unwrap().len(), 1);
        assert!(retention_popup::memory_rows(&elsewhere).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn queue_writes_each_deck_gap() {
        let one = "\
#separator:Tab
#html:false
#notetype:Basic
#deck:One
#columns:Front\tBack\tguid
#guid column:3
one\ta\tguidOne0001
";
        let two = "\
#separator:Tab
#html:false
#notetype:Basic
#deck:Two
#columns:Front\tBack\tguid
#guid column:3
two\tb\tguidTwo0001
";
        let decks = r#"[{"name":"One","delivery":{"start":0,"end":1440,"gap":2}}]"#;
        let dir = import("fixture", one, ROOT_SECONDS, Some(decks));
        let root = retention_popup::open_root(&dir, "fixture").unwrap();
        retention_popup::import_text(&root, two).unwrap();
        remember(&dir, "fixture", "guidOne0001", 0);
        remember(&dir, "fixture", "guidTwo0001", 0);
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert!(review.pause(-1).saved);
        assert!(review.resume(NOW).saved);
        assert_eq!(review.hold.remaining(), 2);
        assert!(review.review_now(NOW).open_corner);
        assert_eq!(review.grade(Grade::Good, NOW), Save::Done);
        assert!(review.advance_queue(NOW).open_corner);
        assert_eq!(review.grade(Grade::Good, NOW), Save::Done);
        assert!(review.advance_queue(NOW).close_corner);
        let text = std::fs::read_to_string(dir.join("roots/fixture/shown.json")).unwrap();
        assert_eq!(allowed_for(&text, "One"), NOW + 120);
        assert_eq!(allowed_for(&text, "Two"), NOW + 5);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn grade_removes_a_defer() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        std::fs::write(
            dir.join("roots/fixture/pause.json"),
            r#"{"version":1,"start_unix":1,"shown":null,"defer":[{"deck":"Spanish::Verbs","guid":"abc123XYZ0","ord":0,"due_unix":0}]}"#,
        )
        .unwrap();
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert!(matches!(review.tick(NOW, 0), Tick::Open(_)));
        assert_eq!(review.grade(Grade::Good, NOW), Save::Done);
        assert!(review.hold.defers().is_empty());
        assert!(!dir.join("roots/fixture/pause.json").is_file());
        let mut again = Review::new();
        assert!(again.load(&dir, "fixture"));
        assert!(again.hold.defers().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn finished_retry_stays_out_of_the_set() {
        let dir = import(
            "fixture",
            include_str!("../fixtures/basic.txt"),
            ROOT_SECONDS,
            None,
        );
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert_open_prompt(&mut review, NOW, "hablar");
        let shown_path = dir.join("roots/fixture/shown.json");
        std::fs::create_dir(&shown_path).unwrap();
        assert_eq!(review.grade(Grade::Again, NOW), Save::MemoryOnly);
        assert!(!review.pause(NOW).saved);
        assert!(review.card().is_some());
        std::fs::remove_dir(&shown_path).unwrap();
        assert!(review.pause(-1).saved);
        let root = retention_popup::open_root(&dir, "fixture").unwrap();
        let due = retention_popup::memory_rows(&root).unwrap()[0].due_unix;
        assert!(due > NOW);
        assert!(review.resume(NOW).saved);
        assert_eq!(review.hold.phase(), crate::pause::Phase::Running);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn second_pause_and_other_root_keep_the_first_hold() {
        let dir = scratch();
        let first = retention_popup::open_root(&dir, "fixture").unwrap();
        retention_popup::import_text(&first, include_str!("../fixtures/basic.txt")).unwrap();
        std::fs::write(dir.join("roots/fixture/root.json"), ROOT_SECONDS).unwrap();
        let second = retention_popup::open_root(&dir, "other").unwrap();
        retention_popup::import_text(&second, include_str!("../fixtures/basic.txt")).unwrap();
        std::fs::write(dir.join("roots/other/root.json"), ROOT_SECONDS).unwrap();
        remember(&dir, "fixture", "abc123XYZ0", 0);
        let mut review = Review::new();
        assert!(review.load(&dir, "fixture"));
        assert!(review.pause(-1).saved);
        assert!(review.resume(NOW).saved);
        assert_eq!(review.hold.phase(), crate::pause::Phase::Asking);
        let count = review.hold.set().len();
        assert!(count > 0);
        assert!(review.load(&dir, "other"));
        assert_eq!(review.hold.root_id(), Some("fixture"));
        assert_eq!(review.hold.phase(), crate::pause::Phase::Asking);
        assert_eq!(review.hold.set().len(), count);
        assert!(review.blocks_corner());
        assert!(review.load(&dir, "fixture"));
        assert_eq!(review.hold.root_id(), Some("fixture"));
        assert_eq!(review.hold.phase(), crate::pause::Phase::Asking);
        assert_eq!(review.hold.set().len(), count);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_defer_supplies_the_due_until_a_memory_row_exists() {
        let rows = Vec::new();
        let defers = vec![crate::pause::Defer {
            deck: "Words".into(),
            guid: "g".into(),
            ord: 0,
            due_unix: NOW + 86_400,
        }];
        assert_eq!(due_of(&rows, &defers, "Words", "g", 0), Some(NOW + 86_400));
        let row = retention_popup::MemoryRow {
            guid: "g".into(),
            ord: 0,
            stability: 1.0,
            difficulty: 1.0,
            stability_fast: 1.0,
            due_unix: 0,
        };
        assert_eq!(due_of(&[row], &defers, "Words", "g", 0), Some(0));
    }

    fn allowed_for(text: &str, deck: &str) -> i64 {
        let needle = format!("\"deck\":\"{deck}\"");
        let rest = text.split_once(&needle).unwrap().1;
        let rest = rest.split_once("\"next_allowed\":").unwrap().1;
        let end = rest
            .find(|ch: char| !ch.is_ascii_digit() && ch != '-')
            .unwrap();
        rest[..end].parse().unwrap()
    }

    fn shown_or_zero(dir: &Path, id: &str) -> i64 {
        let path = dir.join("roots").join(id).join("shown.json");
        if !path.is_file() {
            return 0;
        }
        shown(dir, id)
    }

    fn assert_open_prompt(review: &mut Review, now: i64, text: &str) {
        assert_open_prompt_at(review, now, 0, text);
    }

    fn assert_open_prompt_at(review: &mut Review, now: i64, offset: i64, text: &str) {
        match review.tick(now, offset) {
            Tick::Open(Card::Prompt { text: got }) => assert_eq!(got, text),
            other => panic!("{other:?}"),
        }
    }

    fn assert_hold_prompt(review: &mut Review, now: i64, text: &str) {
        match review.tick(now, 0) {
            Tick::Hold(Card::Prompt { text: got }) => assert_eq!(got, text),
            other => panic!("{other:?}"),
        }
    }

    fn assert_choice_prompt(review: &mut Review, now: i64) {
        match review.tick(now, 0) {
            Tick::Open(Card::Choice { prompt, picked, .. }) => {
                assert_eq!(prompt, "Which of these are FSRS grades?");
                assert!(picked.is_empty());
            }
            other => panic!("{other:?}"),
        }
    }

    fn assert_due(dir: &Path, guid: &str, grade: Grade, now: i64) {
        let scheduled = retention_popup::schedule(None, 0, grade, now).unwrap();
        let root = retention_popup::open_root(dir, "fixture").unwrap();
        let rows = retention_popup::memory_rows(&root).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].guid, guid);
        assert_eq!(rows[0].ord, 0);
        assert_eq!(rows[0].due_unix, scheduled.due_unix);
    }

    fn shown(dir: &Path, id: &str) -> i64 {
        let text = std::fs::read_to_string(dir.join("roots").join(id).join("shown.json")).unwrap();
        let key = "\"next_allowed\":";
        let rest = text.split_once(key).unwrap().1;
        let end = rest
            .find(|ch: char| !ch.is_ascii_digit() && ch != '-')
            .unwrap();
        rest[..end].parse().unwrap()
    }

    fn remember(dir: &Path, id: &str, guid: &str, ord: i64) {
        let root = retention_popup::open_root(dir, id).unwrap();
        retention_popup::write_memory_row(
            &root,
            &retention_popup::MemoryRow {
                guid: guid.into(),
                ord,
                stability: 1.0,
                difficulty: 1.0,
                stability_fast: 1.0,
                due_unix: 1,
            },
        )
        .unwrap();
    }

    fn import(id: &str, notes: &str, root_json: &str, decks: Option<&str>) -> PathBuf {
        let dir = scratch();
        let root = retention_popup::open_root(&dir, id).unwrap();
        retention_popup::import_text(&root, notes).unwrap();
        let base = dir.join("roots").join(id);
        std::fs::write(base.join("root.json"), root_json).unwrap();
        if let Some(text) = decks {
            std::fs::write(base.join("decks.json"), text).unwrap();
        }
        dir
    }

    fn scratch() -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("retention-review-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
