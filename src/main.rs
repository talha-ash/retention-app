//! Control card, and a due card in the corner you picked.

mod ask;
mod desk;
mod editor;
mod host;
mod library;
mod markdown;
mod pause;
mod review;
mod session;
mod smoke;
mod status;
mod tray;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use iced::widget::shader::Shader;
use iced::widget::{
    Column, Row, Space, Stack, button, column, container, mouse_area, row, scrollable, text,
    text_input,
};
use iced::{Background, Border, Color, Element, Length, Subscription, Task, Theme};
use iced_layershell::build_pattern::daemon;
use iced_layershell::reexport::{
    Anchor, KeyboardInteractivity, Layer, NewLayerShellSettings, OutputOption,
};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use iced_layershell::to_layer_message;

const BG: Color = Color::from_rgb8(0x24, 0x25, 0x2b);
const SURFACE: Color = Color::from_rgb8(0x1c, 0x1d, 0x22);
const FG: Color = Color::from_rgb8(0xe7, 0xe8, 0xec);
const MUTED: Color = Color::from_rgb8(0x93, 0x96, 0xa3);
const ACCENT: Color = Color::from_rgb8(0x6e, 0x9e, 0xeb);
const LINE: Color = Color::from_rgb8(0x3c, 0x3f, 0x4a);
const ON_ACCENT: Color = Color::from_rgb8(0xf7, 0xf8, 0xfb);
const QUIET: Color = Color::from_rgb8(0x2e, 0x30, 0x38);
const KEEP_FILL: Color = Color::from_rgb8(0x24, 0x32, 0x4a);
const DANGER: Color = Color::from_rgb8(0xc4, 0x3c, 0x44);
const DANGER_HOVER: Color = Color::from_rgb8(0xd2, 0x4a, 0x52);
const DANGER_HOT: Color = Color::from_rgb8(0xe6, 0x58, 0x5e);
const DANGER_ON: Color = Color::from_rgb8(0xff, 0xf4, 0xf2);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Study,
    Keep,
    File,
    Danger,
    Nudge,
}

const TREE_ROW: f32 = 34.0;
const TREE_SPINE: f32 = 8.0;
const TREE_TRACK: f32 = 12.0;
const TREE_GUTTER: f32 = 28.0;

fn boot_stream() -> impl iced::futures::Stream<Item = Message> + Send + 'static {
    iced::stream::channel(1, async |mut sender| {
        let _ = sender.try_send(Message::Boot);
        std::future::pending::<()>().await;
    })
}

fn listen(event: iced::Event, _: iced::event::Status, id: iced::window::Id) -> Option<Message> {
    match event {
        iced::Event::Window(iced::window::Event::Opened { .. }) => Some(Message::Opened(id)),
        iced::Event::Window(iced::window::Event::CloseRequested | iced::window::Event::Closed) => {
            Some(Message::CloseRequested(id))
        }
        _ => None,
    }
}

const POPUP_SIZE: (u32, u32) = (
    460 + (2.0 * smoke::PAD) as u32,
    360 + (2.0 * smoke::PAD) as u32,
);
const MARGIN: i32 = 16;

fn main() -> iced_layershell::Result {
    let Some(pid_file) = claim_process() else {
        std::process::exit(0);
    };
    let result = daemon(App::new, "retention-controls", App::update, App::view)
        .subscription(App::subscription)
        .theme(|_: &App, _: iced::window::Id| Theme::Dark)
        .style(|_, theme| iced::theme::Style {
            background_color: Color::TRANSPARENT,
            text_color: theme.palette().text,
        })
        .settings(Settings {
            layer_settings: LayerShellSettings {
                anchor: Anchor::Top | Anchor::Left,
                layer: Layer::Top,
                exclusive_zone: 0,
                size: None,
                margin: (0, 0, 0, 0),
                keyboard_interactivity: KeyboardInteractivity::None,
                start_mode: StartMode::Background,
                events_transparent: false,
            },
            ..Default::default()
        })
        .antialiasing(false)
        .run();
    drop(pid_file);
    result
}

struct PidFile {
    path: PathBuf,
    pid: u32,
}

impl Drop for PidFile {
    fn drop(&mut self) {
        let owned = std::fs::read_to_string(&self.path)
            .ok()
            .is_some_and(|text| text.trim() == self.pid.to_string());
        if owned {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn claim_process() -> Option<PidFile> {
    let path = pid_path();
    let pid = std::process::id();
    let recorded = std::fs::read_to_string(&path)
        .ok()
        .as_deref()
        .and_then(parse_pid);
    if pid_busy(recorded, pid, proc_alive) {
        return None;
    }
    let _ = std::fs::write(&path, format!("{pid}\n"));
    Some(PidFile { path, pid })
}

fn pid_path() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("retention-popup.pid"),
        _ => PathBuf::from("/tmp/retention-popup.pid"),
    }
}

fn parse_pid(text: &str) -> Option<u32> {
    text.trim().parse().ok()
}

fn proc_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

fn pid_busy(recorded: Option<u32>, self_pid: u32, alive: impl Fn(u32) -> bool) -> bool {
    match recorded {
        Some(pid) if pid != self_pid && alive(pid) => true,
        _ => false,
    }
}

struct App {
    offset: i64,
    review: review::Review,
    data: Option<PathBuf>,
    editor: editor::Editor,
    desk: desk::Desk<iced::window::Id>,
    popup_id: Option<iced::window::Id>,
    closing_popup: Option<iced::window::Id>,
    sitting: ask::Sitting,
    ask_error: String,
    ask_id: Option<iced::window::Id>,
    closing_ask: Option<iced::window::Id>,
    tray: tray::TrayHandle,
    opened_at: Option<Instant>,
    ask_at: Option<Instant>,
    shown_at: Instant,
    smoke_time: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pane {
    Card,
    Desk,
}

fn pane_for(
    id: iced::window::Id,
    popup: Option<iced::window::Id>,
    closing: Option<iced::window::Id>,
) -> Pane {
    if popup == Some(id) || closing == Some(id) {
        Pane::Card
    } else {
        Pane::Desk
    }
}

fn corner_anchor(corner: review::Corner) -> Anchor {
    match corner {
        review::Corner::TopLeft => Anchor::Top | Anchor::Left,
        review::Corner::TopRight => Anchor::Top | Anchor::Right,
        review::Corner::BottomLeft => Anchor::Bottom | Anchor::Left,
        review::Corner::BottomRight => Anchor::Bottom | Anchor::Right,
    }
}

#[to_layer_message(multi)]
#[derive(Debug, Clone)]
enum Message {
    Pick(review::Corner),
    Tick,
    ShowAnswer,
    Toggle(String),
    Glow,
    Continue,
    Grade(retention_popup::Grade),
    Quit,
    NewRoot,
    ToggleBranch(String),
    NewDeckIn(String),
    OpenDeck(String, String),
    Run(String),
    StartUp,
    StartDown,
    EndUp,
    EndDown,
    GapUp,
    GapDown,
    ImportDeck,
    Study,
    ToggleCards,
    FilesPicked(Result<Vec<PathBuf>, String>),
    FormSeparator(usize, char),
    FormKind(usize, Option<retention_popup::NoteKind>),
    FormDeck(usize, String),
    FormColumns(usize, String),
    FormRow1(usize),
    FormDuplicate(usize, retention_popup::Duplicate),
    ConfirmImport,
    CancelImport,
    Export,
    Settings,
    #[allow(dead_code)]
    Notes,
    NameChanged(String),
    SavePage,
    EditRoot(String),
    EditDeck(String),
    AskDelete,
    ConfirmDelete,
    CancelDelete,
    AskCount(String),
    AskFrom(String),
    AskTo(String),
    AskFilter(ask::GradePick),
    AskStart,
    AskShow,
    AskNext,
    AskClose,
    AskQuery(String),
    AskMore(String),
    DeckQuery(String),
    DeckSelect { root: String, name: String },
    DeckBack,
    Opened(iced::window::Id),
    CloseRequested(iced::window::Id),
    Boot,
    Background,
    Tray(tray::TrayEvent),
    Drag,
}

impl App {
    fn new() -> Self {
        let requested = std::env::var("RETENTION_ROOT").ok();
        let data = data_dir();
        let chosen = data.as_ref().and_then(|dir| {
            review::Review::choose_root(dir, requested.as_deref().filter(|id| !id.is_empty()))
        });
        let mut review = review::Review::new();
        if let Some(dir) = data.as_ref() {
            review.load_for_study(dir, chosen.as_deref());
        }
        let mut editor = editor::Editor::load(data.as_deref().unwrap_or(Path::new("")));
        if let Some(id) = &chosen {
            editor.open_saved(id);
        }
        let offset = startup_offset();
        let tray = tray::TrayHandle::start();
        tray.set_face(review.tray_face(unix_now(), offset));
        Self {
            offset,
            review,
            data,
            editor,
            desk: desk::Desk::absent(),
            popup_id: None,
            closing_popup: None,
            sitting: ask::Sitting::Closed,
            ask_error: String::new(),
            ask_id: None,
            closing_ask: None,
            tray,
            opened_at: None,
            ask_at: None,
            shown_at: Instant::now(),
            smoke_time: 0.0,
        }
    }

    fn subscription(state: &Self) -> Subscription<Message> {
        let tick = iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick);
        let glow = state.popup_id.is_some()
            || state.ask_id.is_some()
            || matches!(state.desk.phase(), desk::Phase::Shown(_));
        let smoke =
            glow.then(|| iced::time::every(Duration::from_millis(32)).map(|_| Message::Glow));
        Subscription::batch(
            std::iter::once(tick)
                .chain(smoke)
                .chain(std::iter::once(iced::event::listen_with(listen)))
                .chain(std::iter::once(Subscription::run(boot_stream)))
                .chain(std::iter::once(tray::subscription().map(Message::Tray))),
        )
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Pick(corner) => {
                self.review.set_corner(corner);
                Task::none()
            }
            Message::Tick => {
                let task = if self.review.blocks_corner() {
                    self.on_tick()
                } else {
                    self.open_due()
                };
                self.tray
                    .set_face(self.review.tray_face(unix_now(), self.offset));
                task
            }
            Message::ShowAnswer => {
                let _ = self.review.reveal();
                Task::none()
            }
            Message::Toggle(id) => {
                let _ = self.review.toggle(&id);
                Task::none()
            }
            Message::Continue => self.commit_review(),
            Message::Grade(grade) => self.grade(grade),
            Message::Glow => {
                self.smoke_time = self.shown_at.elapsed().as_secs_f32();
                Task::none()
            }
            Message::Quit => iced::exit(),
            Message::NewRoot => {
                let follow = self.editor.new_root();
                self.follow(follow)
            }
            Message::ToggleBranch(id) => {
                self.editor.toggle_branch(&id);
                Task::none()
            }
            Message::NewDeckIn(id) => {
                let follow = self.editor.new_deck_in(&id);
                self.follow(follow)
            }
            Message::OpenDeck(library, deck) => {
                let follow = self.editor.open_deck(&library, &deck);
                self.follow(follow)
            }
            Message::Run(name) => {
                let follow = self.editor.run_deck(&name);
                self.follow(follow)
            }
            Message::StartUp => {
                self.editor.nudge(editor::Step::Start, true);
                Task::none()
            }
            Message::StartDown => {
                self.editor.nudge(editor::Step::Start, false);
                Task::none()
            }
            Message::EndUp => {
                self.editor.nudge(editor::Step::End, true);
                Task::none()
            }
            Message::EndDown => {
                self.editor.nudge(editor::Step::End, false);
                Task::none()
            }
            Message::GapUp => {
                self.editor.nudge(editor::Step::Gap, true);
                Task::none()
            }
            Message::GapDown => {
                self.editor.nudge(editor::Step::Gap, false);
                Task::none()
            }
            Message::ImportDeck => {
                let deck = match self.editor.place() {
                    editor::Place::Inside(editor::Focus::Deck(name)) => Some(name.clone()),
                    _ => None,
                };
                self.editor.aim_import(deck);
                Task::perform(choose_files(), Message::FilesPicked)
            }
            Message::Study => self.study_now(),
            Message::ToggleCards => {
                self.editor.toggle_cards();
                Task::none()
            }
            Message::FilesPicked(Ok(paths)) => {
                self.editor.offer_files(paths);
                Task::none()
            }
            Message::FilesPicked(Err(reason)) => {
                self.editor.aim_import(None);
                self.editor.set_status(reason);
                Task::none()
            }
            Message::FormSeparator(index, separator) => {
                self.editor.set_separator(index, separator);
                Task::none()
            }
            Message::FormKind(index, kind) => {
                self.editor.set_kind(index, kind);
                Task::none()
            }
            Message::FormDeck(index, deck) => {
                self.editor.set_deck(index, deck);
                Task::none()
            }
            Message::FormColumns(index, columns) => {
                self.editor.set_columns(index, columns);
                Task::none()
            }
            Message::FormRow1(index) => {
                self.editor.toggle_row1(index);
                Task::none()
            }
            Message::FormDuplicate(index, duplicate) => {
                self.editor.set_duplicate(index, duplicate);
                Task::none()
            }
            Message::ConfirmImport => {
                let follow = self.editor.confirm_import();
                self.follow(follow)
            }
            Message::CancelImport => {
                self.editor.cancel_import();
                Task::none()
            }
            Message::Export => {
                let follow = self.editor.export();
                self.follow(follow)
            }
            Message::Settings => {
                self.editor.settings();
                Task::none()
            }
            Message::Notes => {
                self.editor.notes();
                Task::none()
            }
            Message::NameChanged(value) => {
                self.editor.set_name(value);
                Task::none()
            }
            Message::SavePage => {
                let follow = self.editor.save_page();
                self.follow(follow)
            }
            Message::EditRoot(id) => {
                let follow = self.editor.open_root(&id);
                self.follow(follow)
            }
            Message::EditDeck(name) => {
                self.editor.edit_deck(&name);
                Task::none()
            }
            Message::AskDelete => {
                self.editor.ask_delete();
                Task::none()
            }
            Message::CancelDelete => {
                self.editor.cancel_delete();
                Task::none()
            }
            Message::ConfirmDelete => {
                let follow = self.editor.confirm_delete();
                self.follow(follow)
            }
            Message::Opened(id) => self.opened(id),
            Message::Boot => self.apply_desk(desk::DeskInput::ShellReady),
            Message::Background => self.apply_desk(desk::DeskInput::Background),
            Message::Tray(tray::TrayEvent::Open) => self.apply_desk(desk::DeskInput::Foreground),
            Message::Tray(tray::TrayEvent::Quit) => iced::exit(),
            Message::Tray(tray::TrayEvent::Pause) => {
                let now = unix_now();
                let act = self.review.pause(now);
                self.sync_pause(act, now)
            }
            Message::Tray(tray::TrayEvent::Resume) => {
                let now = unix_now();
                let act = self.review.resume(now);
                self.sync_pause(act, now)
            }
            Message::Tray(tray::TrayEvent::ReviewNow) => {
                let now = unix_now();
                let act = self.review.review_now(now);
                self.sync_pause(act, now)
            }
            Message::Tray(tray::TrayEvent::ShowTomorrow) => {
                let now = unix_now();
                let act = self.review.show_tomorrow(now);
                self.sync_pause(act, now)
            }
            Message::Tray(tray::TrayEvent::AskNow) => self.begin_sitting(ask::Sitting::ask_form()),
            Message::Tray(tray::TrayEvent::Search) => self.begin_sitting(ask::Sitting::Search {
                query: String::new(),
                open: Vec::new(),
            }),
            Message::Tray(tray::TrayEvent::DeckStatus) => {
                self.begin_sitting(ask::Sitting::Decks(status::View::new()))
            }
            Message::AskCount(value) => {
                self.ask_error.clear();
                self.sitting.set_count(value);
                Task::none()
            }
            Message::AskFrom(value) => {
                self.ask_error.clear();
                self.sitting.set_from(value);
                Task::none()
            }
            Message::AskTo(value) => {
                self.ask_error.clear();
                self.sitting.set_to(value);
                Task::none()
            }
            Message::AskFilter(filter) => {
                self.ask_error.clear();
                self.sitting.set_filter(filter);
                Task::none()
            }
            Message::AskQuery(value) => {
                self.sitting.set_query(value);
                Task::none()
            }
            Message::AskMore(key) => {
                self.sitting.toggle_open(key);
                Task::none()
            }
            Message::DeckQuery(value) => {
                if let ask::Sitting::Decks(view) = &mut self.sitting {
                    view.set_query(value);
                }
                Task::none()
            }
            Message::DeckSelect { root, name } => {
                if let ask::Sitting::Decks(view) = &mut self.sitting {
                    view.select(root, name);
                }
                Task::none()
            }
            Message::DeckBack => {
                if let ask::Sitting::Decks(view) = &mut self.sitting {
                    view.back();
                }
                Task::none()
            }
            Message::AskStart => match self.sitting.start(&self.review.snapshot()) {
                Ok(()) => {
                    self.ask_error.clear();
                    Task::none()
                }
                Err(reason) => {
                    self.ask_error = reason;
                    Task::none()
                }
            },
            Message::AskShow => {
                self.sitting.show_answer();
                Task::none()
            }
            Message::AskNext => {
                if self.sitting.advance() {
                    self.close_sitting()
                } else {
                    Task::none()
                }
            }
            Message::AskClose => self.close_sitting(),
            Message::CloseRequested(id) => {
                if self.closing_ask == Some(id) {
                    self.closing_ask = None;
                    Task::none()
                } else if self.ask_id == Some(id) {
                    self.close_sitting()
                } else if self.closing_popup == Some(id) {
                    self.closing_popup = None;
                    Task::none()
                } else if self.popup_id == Some(id) {
                    self.dismiss()
                } else {
                    self.apply_desk(desk::DeskInput::Close(id))
                }
            }
            Message::Drag => match self.desk.drag_id() {
                Some(id) => iced::window::drag(id),
                None => Task::none(),
            },
            _ => Task::none(),
        }
    }

    fn follow(&mut self, follow: editor::Follow) -> Task<Message> {
        match follow {
            editor::Follow::Stay => Task::none(),
            editor::Follow::Reload => {
                self.reload_study();
                Task::none()
            }
            editor::Follow::ReloadAndClose => {
                self.reload_study();
                self.dismiss()
            }
        }
    }

    fn reload_study(&mut self) {
        let Some(dir) = self.data.clone() else {
            return;
        };
        let Some(id) = self.editor.catalog().open_id().map(str::to_string) else {
            self.review.load_for_study(&dir, None);
            return;
        };
        let _ = self.review.load(&dir, &id);
    }

    fn grade(&mut self, grade: retention_popup::Grade) -> Task<Message> {
        let queue = self.review.draining();
        let now = unix_now();
        let saved = self.review.grade(grade, now);
        self.finish_saved(queue, saved, now)
    }

    fn commit_review(&mut self) -> Task<Message> {
        let queue = self.review.draining();
        let now = unix_now();
        let saved = self.review.commit(now);
        self.finish_saved(queue, saved, now)
    }

    fn finish_saved(&mut self, queue: bool, saved: review::Save, now: i64) -> Task<Message> {
        if queue {
            if saved != review::Save::Done {
                return Task::none();
            }
            let act = self.review.advance_queue(now);
            return self.sync_pause(act, now);
        }
        self.after_save(saved)
    }

    fn after_save(&mut self, saved: review::Save) -> Task<Message> {
        match saved {
            review::Save::Done => {
                self.review.dismiss();
                self.open_due()
            }
            review::Save::MemoryOnly | review::Save::Held => Task::none(),
        }
    }

    fn dismiss(&mut self) -> Task<Message> {
        self.review.dismiss();
        self.close_popup()
    }

    fn on_tick(&mut self) -> Task<Message> {
        match self.review.on_tick(unix_now(), self.offset) {
            review::TickGate::Leave => Task::none(),
            review::TickGate::Close => self.close_popup(),
            review::TickGate::Show => self.ensure_popup(),
        }
    }

    fn open_due(&mut self) -> Task<Message> {
        if self.sitting.is_open() {
            return Task::none();
        }
        match self.review.tick(unix_now(), self.offset) {
            review::Tick::Wait => self.close_popup(),
            review::Tick::Open(_) | review::Tick::Hold(_) => self.ensure_popup(),
        }
    }

    fn sync_pause(&mut self, act: review::Act, now: i64) -> Task<Message> {
        self.tray
            .set_face(self.review.tray_face(unix_now(), self.offset));
        if act.log {
            eprintln!("{}", self.review.pause_log(now));
        }
        if act.open_corner {
            return self.ensure_popup();
        }
        if act.close_corner {
            return self.close_popup();
        }
        Task::none()
    }

    fn ensure_popup(&mut self) -> Task<Message> {
        if self.popup_id.is_some() {
            return Task::none();
        }
        let (id, task) = Message::layershell_open(NewLayerShellSettings {
            size: Some(POPUP_SIZE),
            layer: Layer::Top,
            anchor: corner_anchor(self.review.corner()),
            exclusive_zone: Some(0),
            margin: Some((MARGIN, MARGIN, MARGIN, MARGIN)),
            keyboard_interactivity: KeyboardInteractivity::None,
            output_option: OutputOption::Active,
            events_transparent: false,
            namespace: Some("retention-card".into()),
        });
        self.popup_id = Some(id);
        self.opened_at = Some(Instant::now());
        task
    }

    fn close_popup(&mut self) -> Task<Message> {
        self.opened_at = None;
        let Some(id) = self.popup_id.take() else {
            return Task::none();
        };
        self.closing_popup = Some(id);
        Task::done(Message::RemoveWindow(id))
    }

    fn begin_sitting(&mut self, sitting: ask::Sitting) -> Task<Message> {
        self.sitting = sitting;
        self.ask_error.clear();
        let close = self.close_popup();
        let open = self.ensure_ask();
        Task::batch([close, open])
    }

    fn ensure_ask(&mut self) -> Task<Message> {
        if self.ask_id.is_some() {
            return Task::none();
        }
        let (id, task) = Message::layershell_open(NewLayerShellSettings {
            size: Some((
                480 + (2.0 * smoke::PAD) as u32,
                560 + (2.0 * smoke::PAD) as u32,
            )),
            layer: Layer::Top,
            anchor: Anchor::Top | Anchor::Left,
            exclusive_zone: Some(0),
            margin: Some((48, 24, 24, 24)),
            keyboard_interactivity: KeyboardInteractivity::OnDemand,
            output_option: OutputOption::Active,
            events_transparent: false,
            namespace: Some("retention-ask".into()),
        });
        self.ask_id = Some(id);
        self.ask_at = Some(Instant::now());
        task
    }

    fn close_sitting(&mut self) -> Task<Message> {
        self.sitting = ask::Sitting::Closed;
        self.ask_error.clear();
        self.ask_at = None;
        let Some(id) = self.ask_id.take() else {
            return Task::none();
        };
        self.closing_ask = Some(id);
        Task::done(Message::RemoveWindow(id))
    }

    fn view(&self, id: iced::window::Id) -> Element<'_, Message> {
        if self.ask_id == Some(id) || self.closing_ask == Some(id) {
            return self.ask_view();
        }
        if pane_for(id, self.popup_id, self.closing_popup) == Pane::Card {
            if self.review.card().is_none() {
                return Space::new().width(Length::Fill).height(Length::Fill).into();
            }
            let time = self
                .opened_at
                .map(|opened| opened.elapsed().as_secs_f32())
                .unwrap_or(0.0);
            Stack::with_children([
                Shader::new(smoke::Smoke::Halo {
                    time,
                    last_grade: self.review.last_grade(),
                })
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
                container(quest_card(self.study_card()))
                    .padding(smoke::PAD)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into(),
            ])
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        } else {
            self.desktop()
        }
    }

    fn opened(&mut self, id: iced::window::Id) -> Task<Message> {
        if self.popup_id == Some(id) || self.ask_id == Some(id) {
            return Task::none();
        }
        let desk_window = match self.desk.phase() {
            desk::Phase::Opening(open) if open == id => true,
            desk::Phase::Shown(shown) if shown == id => true,
            _ => false,
        };
        if desk_window {
            return self.apply_desk(desk::DeskInput::WindowOpened(id));
        }
        let _ = self.apply_desk(desk::DeskInput::ShellSeen(id));
        if self.desk.drag_id().is_some() {
            let (desk, shell) = self.desk.take_shell();
            self.desk = desk;
            return match shell {
                Some(shell) => Task::done(Message::RemoveWindow(shell)),
                None => Task::none(),
            };
        }
        self.apply_desk(desk::DeskInput::ShellReady)
    }

    fn apply_desk(&mut self, input: desk::DeskInput<iced::window::Id>) -> Task<Message> {
        let before = self.desk;
        let (next, effects) = desk::step(before, input, self.tray.ready());
        self.desk = next;
        let mut tasks = Vec::new();
        let mut refused = false;
        for effect in effects {
            match effect {
                desk::DeskEffect::OpenWindow => {
                    if matches!(before.phase(), desk::Phase::Absent | desk::Phase::Hidden) {
                        let (id, task) = Message::base_window_open(
                            iced_layershell::actions::IcedXdgWindowSettings {
                                size: Some((960, 680)),
                                client_side_decorations: false,
                            },
                        );
                        let (desk, _) =
                            desk::step(self.desk, desk::DeskInput::Reserved(id), self.tray.ready());
                        self.desk = desk;
                        tasks.push(task);
                    }
                }
                desk::DeskEffect::CloseWindow(id) => {
                    tasks.push(Task::done(Message::RemoveWindow(id)));
                }
                desk::DeskEffect::RemoveShell(id) => {
                    tasks.push(Task::done(Message::RemoveWindow(id)));
                }
                desk::DeskEffect::Refuse => {
                    refused = true;
                    self.editor.set_status("Tray is not available");
                }
            }
        }
        if matches!(input, desk::DeskInput::Background) && !refused {
            self.editor.clear_status();
        }
        Task::batch(tasks)
    }

    fn desktop(&self) -> Element<'_, Message> {
        column![
            self.top_bar(),
            row![self.rail(), self.page_body()]
                .width(Length::Fill)
                .height(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn top_bar(&self) -> Element<'_, Message> {
        let bar = Row::new()
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .width(Length::Fill)
            .push(text("Retention").size(20).color(FG))
            .push(Space::new().width(Length::Fill))
            .push(bar_item("New library", false, Message::NewRoot))
            .push(bar_item(
                "Settings",
                matches!(self.editor.place(), editor::Place::Settings),
                Message::Settings,
            ));
        mouse_area(
            container(bar)
                .width(Length::Fill)
                .padding(18)
                .style(|_| container::Style {
                    background: Some(Background::Color(SURFACE)),
                    text_color: Some(FG),
                    ..Default::default()
                }),
        )
        .on_press(Message::Drag)
        .into()
    }

    fn rail(&self) -> Element<'_, Message> {
        let open_id = self.editor.catalog().open_id().map(str::to_string);
        let place = self.editor.place().clone();
        let mut tree = Column::new().spacing(6).width(Length::Fill);
        for (lane, branch) in self.editor.catalog().branches().iter().enumerate() {
            let expanded = self.editor.branch_open(&branch.id);
            let library_on = open_id.as_deref() == Some(branch.id.as_str())
                && matches!(place, editor::Place::Inside(editor::Focus::Library));
            let mut group = Column::new().spacing(0).width(Length::Fill);
            group = group.push(library_row(
                &branch.id,
                expanded,
                expanded && !branch.decks.is_empty(),
                library_on,
                lane,
                self.smoke_time,
            ));
            if expanded {
                let count = branch.decks.len();
                for (index, deck) in branch.decks.iter().enumerate() {
                    let deck_on = open_id.as_deref() == Some(branch.id.as_str())
                        && matches!(
                            &place,
                            editor::Place::Inside(editor::Focus::Deck(name)) if name == deck
                        );
                    group = group.push(deck_row(
                        &branch.id,
                        deck,
                        deck_on,
                        index + 1 == count,
                        lane,
                        self.smoke_time,
                    ));
                }
            }
            tree = tree.push(group);
        }
        let body = column![
            scrollable(tree).width(Length::Fill).height(Length::Fill),
            wide("Quit", Role::Danger, Message::Quit),
        ]
        .spacing(10)
        .width(Length::Fill)
        .height(Length::Fill);
        container(body)
            .width(Length::Fixed(272.0))
            .height(Length::Fill)
            .padding(12)
            .style(|_| container::Style {
                background: Some(Background::Color(SURFACE)),
                text_color: Some(FG),
                ..Default::default()
            })
            .into()
    }

    fn page_body(&self) -> Element<'_, Message> {
        let mut body = Column::new().spacing(12).width(Length::Fill);
        body = body.push(text(self.page_title()).size(26).color(FG));
        body = body.push(text(self.page_line()).size(14).color(MUTED));
        if !self.editor.status().is_empty() {
            body = body.push(text(self.editor.status()).size(14).color(ACCENT));
        }
        body = body.push(self.page_content());
        container(scrollable(body))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(28)
            .style(|_| container::Style {
                background: Some(Background::Color(BG)),
                text_color: Some(FG),
                ..Default::default()
            })
            .into()
    }

    fn page_title(&self) -> String {
        match self.editor.place() {
            editor::Place::Libraries => "Libraries".to_string(),
            editor::Place::Inside(editor::Focus::Library) => "Library".to_string(),
            editor::Place::Inside(editor::Focus::Deck(name)) => name.clone(),
            editor::Place::Inside(editor::Focus::Notes) => "Notes".to_string(),
            editor::Place::Settings => "Settings".to_string(),
        }
    }

    fn page_line(&self) -> &'static str {
        match self.editor.place() {
            editor::Place::Libraries => "Each library keeps its own cards.",
            editor::Place::Inside(editor::Focus::Library) => {
                "Turn on up to four decks. Each deck keeps its own hours."
            }
            editor::Place::Inside(editor::Focus::Deck(_)) => {
                "Study these notes now, or import a file into this deck."
            }
            editor::Place::Inside(editor::Focus::Notes) => "Cards in this library.",
            editor::Place::Settings => "Due cards open in this corner.",
        }
    }

    fn page_content(&self) -> Element<'_, Message> {
        match self.editor.place().clone() {
            editor::Place::Libraries => text("Choose a library.").size(14).color(MUTED).into(),
            editor::Place::Inside(editor::Focus::Library) => self.root_page(),
            editor::Place::Inside(editor::Focus::Deck(_)) => self.deck_page(),
            editor::Place::Inside(editor::Focus::Notes) => self.import_page(),
            editor::Place::Settings => self.settings_page(),
        }
    }

    fn root_page(&self) -> Element<'_, Message> {
        let mut decks = Column::new().spacing(8).width(Length::Fill);
        for deck in self.editor.catalog().decks() {
            let label = if deck.schedule.on { "On" } else { "Off" };
            decks = decks.push(
                row![
                    list_row(deck.name.clone(), Message::EditDeck(deck.name.clone())),
                    marked(label, deck.schedule.on, Message::Run(deck.name.clone())),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        column![
            column![
                text_input("Name", self.editor.name())
                    .on_input(Message::NameChanged)
                    .padding(10)
                    .size(16)
                    .width(Length::Fill),
                decks,
            ]
            .spacing(12)
            .width(Length::Fill),
            column![
                heading("Keep"),
                wide("Save", Role::Keep, Message::SavePage),
                self.delete_row(),
            ]
            .spacing(12)
            .width(Length::Fill),
        ]
        .spacing(16)
        .width(Length::Fill)
        .into()
    }

    fn deck_page(&self) -> Element<'_, Message> {
        let name = match self.editor.place() {
            editor::Place::Inside(editor::Focus::Deck(name)) => name.clone(),
            _ => String::new(),
        };
        let cards = if self.editor.cards_open() {
            "Hide cards"
        } else {
            "Show cards"
        };
        let mut cards_group = column![
            heading("Cards"),
            wide("Import into this deck", Role::File, Message::ImportDeck),
        ]
        .spacing(12)
        .width(Length::Fill);
        if let Some(draft) = self.editor.draft() {
            cards_group = cards_group.push(self.import_draft(draft));
        }
        cards_group = cards_group.push(wide(cards, Role::File, Message::ToggleCards));
        if self.editor.cards_open() {
            cards_group = cards_group.push(self.note_list(Some(name.as_str())));
        }
        column![
            text_input("Name", self.editor.name())
                .on_input(Message::NameChanged)
                .padding(10)
                .size(16)
                .width(Length::Fill),
            column![heading("Hours"), self.schedule_editor()]
                .spacing(12)
                .width(Length::Fill),
            column![
                heading("Study"),
                wide("Study now", Role::Study, Message::Study),
            ]
            .spacing(12)
            .width(Length::Fill),
            cards_group,
            column![
                heading("Keep"),
                wide("Save", Role::Keep, Message::SavePage),
                self.delete_row(),
            ]
            .spacing(12)
            .width(Length::Fill),
        ]
        .spacing(16)
        .width(Length::Fill)
        .into()
    }

    fn note_list(&self, deck: Option<&str>) -> Element<'_, Message> {
        let lines: Vec<_> = self
            .editor
            .catalog()
            .notes()
            .iter()
            .filter(|line| deck.is_none_or(|name| line.deck == name))
            .collect();
        if lines.is_empty() {
            let empty = if deck.is_some() {
                "This deck has no notes."
            } else {
                "No notes yet."
            };
            return text(empty).size(14).color(MUTED).into();
        }
        let mut list = Column::new().spacing(6).width(Length::Fill);
        for line in lines {
            let label = match deck {
                Some(_) => line.prompt.clone(),
                None => format!("{}   {}", line.deck, line.prompt),
            };
            list = list.push(text(label).size(14).color(FG));
        }
        list.into()
    }

    fn study_now(&mut self) -> Task<Message> {
        if self.sitting.is_open() {
            self.editor.set_status("Close the ask window first.");
            return Task::none();
        }
        if self.review.blocks_corner() {
            self.editor.set_status("Cards are paused.");
            return Task::none();
        }
        let deck = match self.editor.place() {
            editor::Place::Inside(editor::Focus::Deck(name)) => Some(name.clone()),
            _ => None,
        };
        if self
            .review
            .study_now(deck.as_deref(), unix_now(), self.offset)
        {
            self.tray
                .set_face(self.review.tray_face(unix_now(), self.offset));
            self.ensure_popup()
        } else {
            self.editor.set_status("No card to study.");
            Task::none()
        }
    }

    fn import_page(&self) -> Element<'_, Message> {
        if self.editor.catalog().open_id().is_none() {
            return text("Choose a library first.").size(14).color(MUTED).into();
        }
        let mut list = Column::new().spacing(8).width(Length::Fill);
        list = list.push(self.note_list(None));
        list = list.push(wide("Study now", Role::Study, Message::Study));
        list = list.push(wide("Export notes", Role::File, Message::Export));
        list.into()
    }

    fn import_draft<'a>(&'a self, draft: &'a editor::ImportDraft) -> Element<'a, Message> {
        let mut body = Column::new().spacing(10).width(Length::Fill);
        for (index, path) in draft.paths.iter().enumerate() {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("file");
            body = body.push(text(name).size(16).color(FG));
            if draft.ask.get(index).copied().unwrap_or(false) {
                if let Some(form) = draft.forms.get(index) {
                    body = body.push(self.sheet_form(index, form));
                }
            }
            if let Some(face) = draft.faces.get(index).filter(|face| !face.is_empty()) {
                body = body.push(text(face).size(14).color(MUTED));
            }
        }
        match &draft.plan {
            Ok(plan) => {
                for file in &plan.files {
                    body = body.push(
                        text(format!(
                            "{}: {} added, {} updated, {} skipped",
                            file.name, file.added, file.updated, file.skipped
                        ))
                        .size(14)
                        .color(FG),
                    );
                    for reason in &file.detail {
                        body = body.push(
                            text(format!("{}: {reason}", file.name))
                                .size(13)
                                .color(MUTED),
                        );
                    }
                    for deck in &file.silent {
                        body = body.push(
                            text(format!("{deck}: its new cards will not show"))
                                .size(13)
                                .color(MUTED),
                        );
                    }
                    for record in &file.records {
                        body = body.push(text(record.place.clone()).size(14).color(FG));
                        if !record.hours.is_empty() {
                            body = body.push(
                                text(format!("{} uses {}", record.deck, record.hours))
                                    .size(13)
                                    .color(MUTED),
                            );
                        }
                    }
                }
                if plan.can_confirm {
                    body = body.push(wide("Confirm", Role::Keep, Message::ConfirmImport));
                }
            }
            Err(reason) => {
                body = body.push(text(reason).size(14).color(ACCENT));
            }
        }
        body.push(wide("Cancel", Role::File, Message::CancelImport))
            .into()
    }

    fn sheet_form<'a>(
        &'a self,
        index: usize,
        form: &'a retention_popup::SheetForm,
    ) -> Element<'a, Message> {
        let columns = form
            .columns
            .as_ref()
            .map(|names| names.join(", "))
            .unwrap_or_default();
        let mut kinds = row![
            chip(
                "From the file",
                form.notetype.is_none(),
                Message::FormKind(index, None)
            ),
            chip(
                "Basic",
                form.notetype == Some(retention_popup::NoteKind::Basic),
                Message::FormKind(index, Some(retention_popup::NoteKind::Basic)),
            ),
            chip(
                "Reversed",
                form.notetype == Some(retention_popup::NoteKind::Reversed),
                Message::FormKind(index, Some(retention_popup::NoteKind::Reversed)),
            ),
        ]
        .spacing(8);
        kinds = kinds.push(chip(
            "Cloze",
            form.notetype == Some(retention_popup::NoteKind::Cloze),
            Message::FormKind(index, Some(retention_popup::NoteKind::Cloze)),
        ));
        kinds = kinds.push(chip(
            "Choice",
            form.notetype == Some(retention_popup::NoteKind::Choice),
            Message::FormKind(index, Some(retention_popup::NoteKind::Choice)),
        ));
        column![
            row![
                chip(
                    "Tab",
                    form.separator == Some('\t'),
                    Message::FormSeparator(index, '\t')
                ),
                chip(
                    "Comma",
                    form.separator == Some(','),
                    Message::FormSeparator(index, ',')
                ),
                chip(
                    "Semicolon",
                    form.separator == Some(';'),
                    Message::FormSeparator(index, ';'),
                ),
            ]
            .spacing(8),
            kinds,
            text_input("Front, Back", &columns)
                .on_input(move |value| Message::FormColumns(index, value))
                .padding(10)
                .size(14)
                .width(Length::Fill),
            marked(
                "Row 1 names the columns",
                form.row1_names,
                Message::FormRow1(index),
            ),
            row![
                chip(
                    "Update within the note type",
                    form.duplicate == retention_popup::Duplicate::Update { same_deck: false },
                    Message::FormDuplicate(
                        index,
                        retention_popup::Duplicate::Update { same_deck: false },
                    ),
                ),
                chip(
                    "Update within the note type and deck",
                    form.duplicate == retention_popup::Duplicate::Update { same_deck: true },
                    Message::FormDuplicate(
                        index,
                        retention_popup::Duplicate::Update { same_deck: true },
                    ),
                ),
            ]
            .spacing(8),
            row![
                chip(
                    "Skip",
                    form.duplicate == retention_popup::Duplicate::Skip,
                    Message::FormDuplicate(index, retention_popup::Duplicate::Skip),
                ),
                chip(
                    "Add as new",
                    form.duplicate == retention_popup::Duplicate::AddNew,
                    Message::FormDuplicate(index, retention_popup::Duplicate::AddNew),
                ),
            ]
            .spacing(8),
        ]
        .spacing(8)
        .width(Length::Fill)
        .into()
    }

    fn settings_page(&self) -> Element<'_, Message> {
        column![
            text("Corner").size(13).color(MUTED),
            row![
                chip(
                    review::Corner::TopLeft.label(),
                    self.review.corner() == review::Corner::TopLeft,
                    Message::Pick(review::Corner::TopLeft),
                ),
                chip(
                    review::Corner::TopRight.label(),
                    self.review.corner() == review::Corner::TopRight,
                    Message::Pick(review::Corner::TopRight),
                ),
            ]
            .spacing(8),
            row![
                chip(
                    review::Corner::BottomLeft.label(),
                    self.review.corner() == review::Corner::BottomLeft,
                    Message::Pick(review::Corner::BottomLeft),
                ),
                chip(
                    review::Corner::BottomRight.label(),
                    self.review.corner() == review::Corner::BottomRight,
                    Message::Pick(review::Corner::BottomRight),
                ),
            ]
            .spacing(8),
            text("Hide this window. The tray icon brings it back.")
                .size(14)
                .color(MUTED),
            wide("Run in background", Role::File, Message::Background),
        ]
        .spacing(10)
        .into()
    }

    fn schedule_editor(&self) -> Element<'_, Message> {
        column![
            draft_row(
                format!("From {}", clock(self.editor.hours().start())),
                "Earlier",
                Message::StartDown,
                "Later",
                Message::StartUp,
            ),
            draft_row(
                format!("Until {}", clock(self.editor.hours().end())),
                "Earlier",
                Message::EndDown,
                "Later",
                Message::EndUp,
            ),
            draft_row(
                every(self.editor.hours().gap()),
                "Shorter",
                Message::GapDown,
                "Longer",
                Message::GapUp,
            ),
        ]
        .spacing(8)
        .into()
    }

    fn delete_row(&self) -> Element<'_, Message> {
        let asking = matches!(
            (self.editor.pending(), self.editor.place()),
            (
                Some(editor::Pending::Root(_)),
                editor::Place::Inside(editor::Focus::Library)
            ) | (
                Some(editor::Pending::Deck(_)),
                editor::Place::Inside(editor::Focus::Deck(_))
            )
        );
        let (label, confirm) = if matches!(
            self.editor.place(),
            editor::Place::Inside(editor::Focus::Deck(_))
        ) {
            ("Delete deck", "Delete this deck")
        } else {
            ("Delete library", "Delete this library")
        };
        if asking {
            row![
                role_button(confirm, Role::Danger, true, Message::ConfirmDelete),
                wide("Cancel", Role::File, Message::CancelDelete),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .into()
        } else {
            wide(label, Role::Danger, Message::AskDelete)
        }
    }

    fn ask_view(&self) -> Element<'_, Message> {
        let body = if matches!(self.sitting, ask::Sitting::Closed) {
            Column::new().into()
        } else {
            self.ask_body()
        };
        let time = self
            .ask_at
            .map(|opened| opened.elapsed().as_secs_f32())
            .unwrap_or(0.0);
        let last_grade = self.sitting.current().and_then(|(card, _)| card.grade);
        Stack::with_children([
            Shader::new(smoke::Smoke::Halo { time, last_grade })
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
            container(quest_card(body))
                .padding(smoke::PAD)
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
        ])
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn ask_body(&self) -> Element<'_, Message> {
        match &self.sitting {
            ask::Sitting::Closed => Column::new().into(),
            ask::Sitting::AskForm {
                count,
                from,
                to,
                filter,
            } => self.ask_form(count, from, to, *filter),
            ask::Sitting::Asking { cards, index, face } => asking_card(cards, *index, *face),
            ask::Sitting::Search { query, open } => self.search_list(query, open),
            ask::Sitting::Decks(view) => {
                let reports = self.review.deck_reports(unix_now(), self.offset);
                let picked = view.selected.as_ref().and_then(|(root, name)| {
                    reports
                        .iter()
                        .find(|item| &item.root == root && &item.name == name)
                });
                match picked {
                    Some(report) => deck_detail(report),
                    None => deck_list(&reports, &view.query),
                }
            }
        }
    }

    fn ask_form<'a>(
        &'a self,
        count: &'a str,
        from: &'a str,
        to: &'a str,
        filter: ask::GradePick,
    ) -> Element<'a, Message> {
        let found = ask::matched(&self.review.snapshot(), filter);
        let mut body = column![
            ask_header("Ask now"),
            labeled_field("How many", count, Message::AskCount),
            row![
                labeled_field("From", from, Message::AskFrom),
                labeled_field("To", to, Message::AskTo),
            ]
            .spacing(8),
            row![
                chip(
                    "Any",
                    filter == ask::GradePick::Any,
                    Message::AskFilter(ask::GradePick::Any),
                ),
                chip(
                    "Again",
                    filter == ask::GradePick::Again,
                    Message::AskFilter(ask::GradePick::Again),
                ),
                chip(
                    "Hard",
                    filter == ask::GradePick::Hard,
                    Message::AskFilter(ask::GradePick::Hard),
                ),
            ]
            .spacing(6),
            row![
                chip(
                    "Good",
                    filter == ask::GradePick::Good,
                    Message::AskFilter(ask::GradePick::Good),
                ),
                chip(
                    "Easy",
                    filter == ask::GradePick::Easy,
                    Message::AskFilter(ask::GradePick::Easy),
                ),
                chip(
                    "New",
                    filter == ask::GradePick::New,
                    Message::AskFilter(ask::GradePick::New),
                ),
            ]
            .spacing(6),
            text(format!("{found} cards")).size(14).color(MUTED),
        ]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill);
        if !self.ask_error.is_empty() {
            body = body.push(text(self.ask_error.clone()).size(14).color(DANGER));
        }
        body.push(card_button("Start", Message::AskStart)).into()
    }

    fn search_list(&self, query: &str, open: &[String]) -> Element<'_, Message> {
        let library = self.review.snapshot();
        let hits = ask::search(&library, query);
        let mut rows = Column::new().spacing(14).width(Length::Fill);
        for hit in hits {
            let key = ask::card_key(hit);
            let expanded = open.iter().any(|item| item == &key);
            rows = rows.push(search_hit(hit, expanded));
        }
        column![
            ask_header("Search"),
            text_input("Search cards", query)
                .on_input(Message::AskQuery)
                .padding(10)
                .size(16)
                .width(Length::Fill),
            scrollable(rows)
                .spacing(8)
                .width(Length::Fill)
                .height(Length::Fill),
        ]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    }

    fn study_card(&self) -> Element<'_, Message> {
        let Some(card) = self.review.card() else {
            return Column::new().into();
        };
        match card {
            review::Card::Prompt { text } => column![
                reading(&[text.as_str()]),
                card_button("Show answer", Message::ShowAnswer),
            ]
            .spacing(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
            review::Card::Answer { prompt, answer } => {
                let waits = self.review.grade_waits();
                let wait = |index: usize| waits.as_ref().map(|items| items[index].as_str());
                column![
                    reading(&[prompt.as_str(), answer.as_str()]),
                    row![
                        grade_button(
                            "Again",
                            wait(0),
                            Message::Grade(retention_popup::Grade::Again),
                        ),
                        grade_button(
                            "Hard",
                            wait(1),
                            Message::Grade(retention_popup::Grade::Hard),
                        ),
                        grade_button(
                            "Good",
                            wait(2),
                            Message::Grade(retention_popup::Grade::Good),
                        ),
                        grade_button(
                            "Easy",
                            wait(3),
                            Message::Grade(retention_popup::Grade::Easy),
                        ),
                    ]
                    .spacing(8),
                ]
                .spacing(12)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
            }
            review::Card::Choice {
                prompt,
                choices,
                picked,
            } => {
                let mut body = Column::new().spacing(12).width(Length::Fill);
                for block in markdown::blocks(&prompt) {
                    body = body.push(block_line(&block));
                }
                for (id, label) in choices {
                    let on = picked.iter().any(|item| item == &id);
                    body = body.push(choice_row(label, on, Message::Toggle(id)));
                }
                column![
                    scrollable(body)
                        .spacing(8)
                        .width(Length::Fill)
                        .height(Length::Fill),
                    card_button("Continue", Message::Continue),
                ]
                .spacing(12)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
            }
        }
    }
}

fn deck_list<'a>(reports: &[status::DeckReport], query: &'a str) -> Element<'a, Message> {
    let rows = status::listed(reports, query);
    let mut list = Column::new().spacing(8).width(Length::Fill);
    for report in &rows {
        let shared = rows.iter().filter(|item| item.name == report.name).count() > 1;
        list = list.push(deck_button(report, shared));
    }
    column![
        ask_header("Decks"),
        text_input("Search decks", query)
            .on_input(Message::DeckQuery)
            .padding(10)
            .size(16)
            .width(Length::Fill),
        scrollable(list)
            .spacing(8)
            .width(Length::Fill)
            .height(Length::Fill),
    ]
    .spacing(12)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn deck_button(report: &status::DeckReport, shared: bool) -> Element<'static, Message> {
    let title = if shared {
        format!("{} · {}", report.name, report.root)
    } else {
        report.name.clone()
    };
    let body = column![
        text(title)
            .size(16)
            .color(FG)
            .width(Length::Fill)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        text(deck_line(report)).size(14).color(MUTED),
    ]
    .spacing(2)
    .width(Length::Fill);
    button(body)
        .on_press(Message::DeckSelect {
            root: report.root.clone(),
            name: report.name.clone(),
        })
        .width(Length::Fill)
        .padding([8, 12])
        .style(|_, status| control_style(false, status, 12.0))
        .into()
}

fn deck_line(report: &status::DeckReport) -> String {
    if !report.on {
        return "Off".into();
    }
    match report.next_in {
        Some(secs) => wait_label(secs),
        None => "No card coming".into(),
    }
}

fn deck_detail(report: &status::DeckReport) -> Element<'static, Message> {
    let mut status = Column::new().spacing(4).width(Length::Fill);
    status = status.push(heading("Current status"));
    status = status.push(status_line(if report.on { "On" } else { "Off" }));
    status = status.push(status_line(format!(
        "{}–{}",
        clock(report.start_min),
        clock(report.end_min)
    )));
    status = status.push(status_line(every(report.gap_min)));
    status = status.push(status_line(next_card_line(report)));
    status = status.push(status_line(format!("New today {}", report.new_today)));
    let mut tally = Column::new().spacing(4).width(Length::Fill);
    tally = tally.push(heading("Report"));
    if report.on {
        tally = tally.push(status_line(format!("Cards {}", report.cards)));
        tally = tally.push(status_line(format!("New {}", report.unseen)));
        tally = tally.push(status_line(format!("Again {}", report.again)));
        tally = tally.push(status_line(format!("Hard {}", report.hard)));
        tally = tally.push(status_line(format!("Good {}", report.good)));
        tally = tally.push(status_line(format!("Easy {}", report.easy)));
    } else {
        tally = tally.push(status_line(
            "This deck is off, so it is not showing cards.",
        ));
    }
    column![
        row![
            text(report.name.clone())
                .size(20)
                .color(FG)
                .width(Length::Fill)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            back_button(),
            close_button(),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
        .width(Length::Fill),
        scrollable(column![status, tally].spacing(16).width(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill),
    ]
    .spacing(12)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn next_card_line(report: &status::DeckReport) -> String {
    match report.next_in {
        Some(secs) => wait_label(secs),
        None => "No card coming".into(),
    }
}

fn status_line(value: impl Into<String>) -> Element<'static, Message> {
    text(value.into()).size(16).color(FG).into()
}

fn back_button() -> Element<'static, Message> {
    button(text("Back").size(14).color(FG))
        .on_press(Message::DeckBack)
        .padding([6, 10])
        .style(|_, status| control_style(false, status, 8.0))
        .into()
}

fn search_hit(hit: &ask::ListedCard, expanded: bool) -> Element<'static, Message> {
    let key = ask::card_key(hit);
    let mut back = Column::new().spacing(4).width(Length::Fill);
    match ask::fold_back(&hit.answer, expanded) {
        ask::BackFold::Whole(text) => back = back.push(wrapped(text, 15.0, FG)),
        ask::BackFold::Folded(text) => {
            back = back.push(wrapped(text, 15.0, FG));
            back = back.push(more_button("More", key));
        }
        ask::BackFold::Open(text) => {
            back = back.push(wrapped(text, 15.0, FG));
            back = back.push(more_button("Less", key));
        }
    }
    column![
        text(hit.deck.clone()).size(12).color(MUTED),
        text("Front").size(12).color(MUTED),
        wrapped(hit.prompt.clone(), 16.0, FG),
        text("Back").size(12).color(MUTED),
        back,
    ]
    .spacing(2)
    .width(Length::Fill)
    .into()
}

fn wrapped(value: String, size: f32, color: Color) -> Element<'static, Message> {
    text(value)
        .size(size)
        .color(color)
        .width(Length::Fill)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
        .into()
}

fn more_button(label: &'static str, key: String) -> Element<'static, Message> {
    button(text(label).size(14).color(ACCENT))
        .on_press(Message::AskMore(key))
        .padding([2, 0])
        .style(|_, status| control_style(false, status, 8.0))
        .into()
}

fn asking_card(
    cards: &[ask::ListedCard],
    index: usize,
    face: ask::Face,
) -> Element<'_, Message> {
    let Some(card) = cards.get(index) else {
        return column![card_button("Close", Message::AskClose)]
            .spacing(12)
            .into();
    };
    let (lines, action) = match face {
        ask::Face::Front => (
            reading(&[card.prompt.as_str()]),
            card_button("Show answer", Message::AskShow),
        ),
        ask::Face::Open => (
            reading(&[card.prompt.as_str(), card.answer.as_str()]),
            card_button("Next", Message::AskNext),
        ),
    };
    column![
        row![
            text(format!("{} of {}", index + 1, cards.len()))
                .size(14)
                .color(MUTED),
            Space::new().width(Length::Fill),
            close_button(),
        ]
        .align_y(iced::Alignment::Center)
        .width(Length::Fill),
        lines,
        action,
    ]
    .spacing(12)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn ask_header(title: &'static str) -> Element<'static, Message> {
    row![
        text(title).size(20).color(FG),
        Space::new().width(Length::Fill),
        close_button(),
    ]
    .align_y(iced::Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn close_button() -> Element<'static, Message> {
    button(text("Close").size(14).color(FG))
        .on_press(Message::AskClose)
        .padding([6, 10])
        .style(|_, status| control_style(false, status, 8.0))
        .into()
}

fn labeled_field<'a>(
    label: &'static str,
    value: &'a str,
    on_input: impl Fn(String) -> Message + 'a,
) -> Element<'a, Message> {
    column![
        text(label).size(12).color(MUTED),
        text_input(label, value)
            .on_input(on_input)
            .padding(10)
            .size(16)
            .width(Length::Fill),
    ]
    .spacing(4)
    .width(Length::Fill)
    .into()
}

fn reading(parts: &[&str]) -> Element<'static, Message> {
    let mut col = Column::new().spacing(10).width(Length::Fill);
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            col = col.push(Space::new().height(Length::Fixed(8.0)));
        }
        for block in markdown::blocks(part) {
            col = col.push(block_line(&block));
        }
    }
    scrollable(col)
        .spacing(8)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn block_line(block: &markdown::Block) -> Element<'static, Message> {
    let (body, size, bullet) = match block {
        markdown::Block::Heading { level: 1, text } => (text.clone(), 26.0, false),
        markdown::Block::Heading { level: 2, text } => (text.clone(), 22.0, false),
        markdown::Block::Heading { text, .. } => (text.clone(), 20.0, false),
        markdown::Block::Paragraph(text) => (text.clone(), 22.0, false),
        markdown::Block::Item(text) => (text.clone(), 22.0, true),
    };
    let mut spans = Vec::new();
    if bullet {
        spans.push(mark_span("• ", size, iced::Font::default()));
    }
    for mark in markdown::marks(&body) {
        let (value, font) = match mark {
            markdown::Mark::Plain(value) => (value, iced::Font::default()),
            markdown::Mark::Strong(value) => (
                value,
                iced::Font {
                    weight: iced::font::Weight::Bold,
                    ..iced::Font::default()
                },
            ),
            markdown::Mark::Em(value) => (
                value,
                iced::Font {
                    style: iced::font::Style::Italic,
                    ..iced::Font::default()
                },
            ),
        };
        spans.push(mark_span(value, size, font));
    }
    if spans.is_empty() {
        spans.push(mark_span("", size, iced::Font::default()));
    }
    iced::widget::text::Rich::with_spans(spans)
        .size(size)
        .width(Length::Fill)
        .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
        .into()
}

fn mark_span(
    value: impl Into<String>,
    size: f32,
    font: iced::Font,
) -> iced::widget::text::Span<'static, (), iced::Font> {
    iced::widget::text::Span::new(value.into())
        .size(size)
        .font(font)
        .color(FG)
}

fn control_style(on: bool, status: button::Status, radius: f32) -> button::Style {
    button::Style {
        background: if on {
            Some(Background::Color(ACCENT))
        } else if status == button::Status::Hovered {
            Some(Background::Color(Color::from_rgb8(0x2e, 0x30, 0x38)))
        } else {
            None
        },
        text_color: if on { ON_ACCENT } else { FG },
        border: Border {
            radius: radius.into(),
            width: 1.0,
            color: if on { ACCENT } else { LINE },
        },
        ..button::Style::default()
    }
}

fn heading(label: &'static str) -> Element<'static, Message> {
    text(label).size(12).color(MUTED).into()
}

fn list_row(label: impl Into<String>, message: Message) -> Element<'static, Message> {
    button(text(label.into()).size(14).color(FG))
        .on_press(message)
        .width(Length::Fill)
        .padding([8, 12])
        .style(|_, status| button::Style {
            background: quiet_hover(status),
            text_color: FG,
            border: Border {
                radius: 8.0.into(),
                width: 0.0,
                color: Color::TRANSPARENT,
            },
            ..button::Style::default()
        })
        .into()
}

fn quiet_hover(status: button::Status) -> Option<Background> {
    if status == button::Status::Hovered {
        Some(Background::Color(QUIET))
    } else {
        None
    }
}

fn role_mark(color: Color) -> Element<'static, Message> {
    container(Space::new())
        .width(Length::Fixed(8.0))
        .height(Length::Fixed(8.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                color,
                width: 0.0,
                radius: 2.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn role_ink(role: Role, _filled: bool) -> Color {
    match role {
        Role::Study => ON_ACCENT,
        Role::Danger => DANGER_ON,
        Role::Keep | Role::File | Role::Nudge => FG,
    }
}

fn mark_color(role: Role, _filled: bool) -> Color {
    match role {
        Role::Study => ON_ACCENT,
        Role::Keep => ACCENT,
        Role::File | Role::Nudge => LINE,
        Role::Danger => DANGER_ON,
    }
}

fn danger_style(filled: bool, status: button::Status) -> button::Style {
    let color = if filled {
        DANGER_HOT
    } else if status == button::Status::Hovered {
        DANGER_HOVER
    } else {
        DANGER
    };
    button::Style {
        background: Some(Background::Color(color)),
        text_color: DANGER_ON,
        border: Border {
            radius: 10.0.into(),
            width: 0.0,
            color: Color::TRANSPARENT,
        },
        ..button::Style::default()
    }
}

fn role_style(role: Role, filled: bool, status: button::Status) -> button::Style {
    match role {
        Role::Study => button::Style {
            background: Some(Background::Color(ACCENT)),
            text_color: ON_ACCENT,
            border: Border {
                radius: 10.0.into(),
                width: 0.0,
                color: Color::TRANSPARENT,
            },
            ..button::Style::default()
        },
        Role::Keep => button::Style {
            background: Some(Background::Color(KEEP_FILL)),
            text_color: FG,
            border: Border {
                radius: 10.0.into(),
                width: 0.0,
                color: Color::TRANSPARENT,
            },
            ..button::Style::default()
        },
        Role::File => button::Style {
            background: quiet_hover(status),
            text_color: FG,
            border: Border {
                radius: 10.0.into(),
                width: 1.0,
                color: LINE,
            },
            ..button::Style::default()
        },
        Role::Danger => danger_style(filled, status),
        Role::Nudge => button::Style {
            background: quiet_hover(status),
            text_color: FG,
            border: Border {
                radius: 8.0.into(),
                width: 1.0,
                color: LINE,
            },
            ..button::Style::default()
        },
    }
}

fn role_button(
    label: impl Into<String>,
    role: Role,
    filled: bool,
    message: Message,
) -> Element<'static, Message> {
    let label = label.into();
    let ink = role_ink(role, filled);
    let size = if role == Role::Nudge { 13.0 } else { 14.0 };
    let pad: [u16; 2] = match role {
        Role::Study => [12, 14],
        Role::Nudge => [6, 10],
        Role::Keep | Role::File | Role::Danger => [11, 14],
    };
    let content: Element<'static, Message> = if role == Role::Nudge {
        text(label).size(size).color(ink).into()
    } else {
        row![
            role_mark(mark_color(role, filled)),
            text(label).size(size).color(ink).width(Length::Fill),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
        .width(Length::Fill)
        .into()
    };
    let width = if role == Role::Nudge {
        Length::Shrink
    } else {
        Length::Fill
    };
    button(content)
        .on_press(message)
        .width(width)
        .padding(pad)
        .style(move |_, status| role_style(role, filled, status))
        .into()
}

fn action(label: impl Into<String>, message: Message) -> Element<'static, Message> {
    role_button(label, Role::Nudge, false, message)
}

fn wide(label: impl Into<String>, role: Role, message: Message) -> Element<'static, Message> {
    role_button(label, role, false, message)
}

fn marked(label: impl Into<String>, on: bool, message: Message) -> Element<'static, Message> {
    nav_button(label, on, message, Length::Fill)
}

fn bar_item(label: impl Into<String>, on: bool, message: Message) -> Element<'static, Message> {
    button(
        text(label.into())
            .size(14)
            .color(if on { ON_ACCENT } else { FG }),
    )
    .on_press(message)
    .width(Length::Shrink)
    .padding([11, 14])
    .style(move |_, status| {
        if on {
            button::Style {
                background: Some(Background::Color(ACCENT)),
                text_color: ON_ACCENT,
                border: Border {
                    radius: 10.0.into(),
                    width: 1.0,
                    color: ACCENT,
                },
                ..button::Style::default()
            }
        } else {
            role_style(Role::File, false, status)
        }
    })
    .into()
}

fn library_row(
    id: &str,
    expanded: bool,
    tail: bool,
    selected: bool,
    lane: usize,
    time: f32,
) -> Element<'static, Message> {
    let mark = if expanded { "▾" } else { "▸" };
    row![
        tree_icon(mark, 18.0, Message::ToggleBranch(id.to_string())),
        library_gutter(tail, lane, time),
        tree_name(id.to_string(), selected, Message::EditRoot(id.to_string())),
        tree_icon("+", 28.0, Message::NewDeckIn(id.to_string())),
    ]
    .spacing(2)
    .height(Length::Fixed(TREE_ROW))
    .align_y(iced::Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn deck_row(
    library: &str,
    deck: &str,
    selected: bool,
    last: bool,
    lane: usize,
    time: f32,
) -> Element<'static, Message> {
    row![
        Space::new().width(Length::Fixed(18.0)),
        deck_gutter(lane, time, last),
        tree_name(
            deck.to_string(),
            selected,
            Message::OpenDeck(library.to_string(), deck.to_string()),
        ),
    ]
    .spacing(2)
    .height(Length::Fixed(TREE_ROW))
    .align_y(iced::Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn library_gutter(tail: bool, lane: usize, time: f32) -> Element<'static, Message> {
    let node = column![
        Space::new().height(Length::Fill),
        folder_icon(lane_bright(lane)),
        track_vein(tail, lane, time),
    ]
    .spacing(0)
    .width(Length::Fixed(TREE_TRACK))
    .height(Length::Fixed(TREE_ROW));
    container(node)
        .width(Length::Fixed(TREE_GUTTER))
        .height(Length::Fixed(TREE_ROW))
        .into()
}

fn deck_gutter(lane: usize, time: f32, last: bool) -> Element<'static, Message> {
    let spine = column![track_vein(true, lane, time), track_vein(!last, lane, time)]
        .spacing(0)
        .width(Length::Fixed(TREE_TRACK))
        .height(Length::Fixed(TREE_ROW));
    let branch = row![
        Space::new().width(Length::Fixed(TREE_TRACK / 2.0)),
        container(vein(Length::Fill, Length::Fixed(4.0), lane, time))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(iced::alignment::Vertical::Center),
        card_icon(lane_bright(lane)),
    ]
    .spacing(0)
    .align_y(iced::Alignment::Center)
    .width(Length::Fixed(TREE_GUTTER))
    .height(Length::Fixed(TREE_ROW));
    Stack::with_children([spine.into(), branch.into()])
        .width(Length::Fixed(TREE_GUTTER))
        .height(Length::Fixed(TREE_ROW))
        .into()
}

fn track_vein(show: bool, lane: usize, time: f32) -> Element<'static, Message> {
    let mark: Element<'static, Message> = if show {
        vein(Length::Fixed(6.0), Length::Fill, lane, time)
    } else {
        Space::new()
            .width(Length::Fixed(6.0))
            .height(Length::Fill)
            .into()
    };
    container(
        container(mark)
            .width(Length::Fixed(TREE_SPINE))
            .height(Length::Fill)
            .align_x(iced::alignment::Horizontal::Center),
    )
    .width(Length::Fixed(TREE_TRACK))
    .height(Length::Fill)
    .align_x(iced::alignment::Horizontal::Center)
    .into()
}

fn vein(width: Length, height: Length, lane: usize, time: f32) -> Element<'static, Message> {
    Shader::new(smoke::Smoke::Vein { time, lane })
        .width(width)
        .height(height)
        .into()
}

fn lane_bright(lane: usize) -> Color {
    let (_, bright) = smoke::lane(lane);
    Color::from_rgb(bright[0], bright[1], bright[2])
}

fn folder_icon(color: Color) -> Element<'static, Message> {
    column![
        container(Space::new())
            .width(Length::Fixed(7.0))
            .height(Length::Fixed(3.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(color)),
                border: Border {
                    color,
                    width: 0.0,
                    radius: 1.0.into(),
                },
                ..Default::default()
            }),
        container(Space::new())
            .width(Length::Fixed(TREE_TRACK))
            .height(Length::Fixed(8.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(color)),
                border: Border {
                    color,
                    width: 0.0,
                    radius: 1.5.into(),
                },
                ..Default::default()
            }),
    ]
    .spacing(0)
    .width(Length::Fixed(TREE_TRACK))
    .into()
}

fn card_icon(color: Color) -> Element<'static, Message> {
    container(
        container(Space::new())
            .width(Length::Fixed(7.0))
            .height(Length::Fixed(1.0))
            .style(move |_| container::Style {
                background: Some(Background::Color(color)),
                ..Default::default()
            }),
    )
    .width(Length::Fixed(11.0))
    .height(Length::Fixed(13.0))
    .align_x(iced::alignment::Horizontal::Center)
    .align_y(iced::alignment::Vertical::Center)
    .style(move |_| container::Style {
        border: Border {
            color,
            width: 1.0,
            radius: 2.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn tree_name(label: String, on: bool, message: Message) -> Element<'static, Message> {
    button(text(label).size(14).color(if on { ON_ACCENT } else { FG }))
        .on_press(message)
        .width(Length::Fill)
        .padding([4, 6])
        .style(move |_, status| button::Style {
            background: if on {
                Some(Background::Color(ACCENT))
            } else if status == button::Status::Hovered {
                Some(Background::Color(Color::from_rgb8(0x2e, 0x30, 0x38)))
            } else {
                None
            },
            text_color: if on { ON_ACCENT } else { FG },
            border: Border {
                radius: 4.0.into(),
                width: 0.0,
                color: Color::TRANSPARENT,
            },
            ..button::Style::default()
        })
        .into()
}

fn tree_icon(label: &'static str, width: f32, message: Message) -> Element<'static, Message> {
    button(text(label).size(14).color(FG))
        .on_press(message)
        .width(Length::Fixed(width))
        .padding(2)
        .style(|_, status| button::Style {
            background: if status == button::Status::Hovered {
                Some(Background::Color(Color::from_rgb8(0x2e, 0x30, 0x38)))
            } else {
                None
            },
            text_color: FG,
            ..button::Style::default()
        })
        .into()
}


fn nav_button(
    label: impl Into<String>,
    on: bool,
    message: Message,
    width: Length,
) -> Element<'static, Message> {
    button(
        text(label.into())
            .size(14)
            .color(if on { ON_ACCENT } else { FG }),
    )
    .on_press(message)
    .width(width)
    .padding([8, 12])
    .style(move |_, status| control_style(on, status, 8.0))
    .into()
}

fn draft_row(
    label: String,
    lower: &'static str,
    lower_message: Message,
    higher: &'static str,
    higher_message: Message,
) -> Element<'static, Message> {
    row![
        text(label).size(14).color(FG),
        action(lower, lower_message),
        action(higher, higher_message),
    ]
    .spacing(8)
    .into()
}

fn clock(minutes: i64) -> String {
    let minutes = minutes.clamp(0, 1440);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn wait_label(in_secs: i64) -> String {
    if in_secs <= 0 {
        return "due now".into();
    }
    let hours = in_secs / 3600;
    let minutes = (in_secs % 3600) / 60;
    let seconds = in_secs % 60;
    if hours > 0 {
        if minutes == 0 {
            format!("{hours} hr")
        } else {
            format!("{hours} hr {minutes} min")
        }
    } else if seconds == 0 {
        format!("{minutes} min")
    } else {
        format!("{minutes} min {seconds} sec")
    }
}

fn every(minutes: i64) -> String {
    format!("Every {minutes} min")
}

fn chip(label: &str, on: bool, message: Message) -> Element<'_, Message> {
    button(text(label).size(14).color(if on { ON_ACCENT } else { FG }))
        .on_press(message)
        .style(move |_, status| control_style(on, status, 10.0))
        .into()
}

fn quest_card(inner: Element<'_, Message>) -> Element<'_, Message> {
    container(inner)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(22)
        .style(|_| container::Style {
            background: Some(Background::Color(BG)),
            text_color: Some(FG),
            border: Border {
                color: LINE,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn grade_button(
    name: &'static str,
    wait: Option<&str>,
    message: Message,
) -> Element<'static, Message> {
    let body: Element<'static, Message> = match wait {
        Some(wait) => column![
            text(name).size(16).color(FG),
            text(wait.to_string()).size(16).color(FG),
        ]
        .spacing(2)
        .align_x(iced::alignment::Horizontal::Center)
        .width(Length::Fill)
        .into(),
        None => text(name).size(16).color(FG).into(),
    };
    button(body)
        .on_press(message)
        .width(Length::Fill)
        .padding([8, 12])
        .style(|_, status| control_style(false, status, 12.0))
        .into()
}

fn card_button<'a>(label: &'a str, message: Message) -> Element<'a, Message> {
    button(text(label).size(16).color(FG))
        .on_press(message)
        .width(Length::Fill)
        .padding([8, 12])
        .style(|_, status| control_style(false, status, 12.0))
        .into()
}

fn choice_row(label: String, on: bool, message: Message) -> Element<'static, Message> {
    button(text(label).size(16).color(if on { ON_ACCENT } else { FG }))
        .on_press(message)
        .width(Length::Fill)
        .padding(10)
        .style(move |_, status| control_style(on, status, 14.0))
        .into()
}

fn data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME").filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir).join("retention"));
    }
    std::env::var_os("HOME")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join(".local/share/retention"))
}

fn startup_offset() -> i64 {
    let Ok(output) = std::process::Command::new("date").arg("+%z").output() else {
        return 0;
    };
    let Ok(text) = std::str::from_utf8(&output.stdout) else {
        return 0;
    };
    parse_offset(text.trim()).unwrap_or(0)
}

fn parse_offset(text: &str) -> Option<i64> {
    let sign = match text.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    if text.len() != 5 {
        return None;
    }
    let hours: i64 = text[1..3].parse().ok()?;
    let mins: i64 = text[3..5].parse().ok()?;
    if mins >= 60 {
        return None;
    }
    Some(sign * (hours * 3600 + mins * 60))
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|dur| i64::try_from(dur.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

async fn choose_files() -> Result<Vec<PathBuf>, String> {
    let request = ashpd::desktop::file_chooser::SelectedFiles::open_file()
        .title("Import")
        .multiple(true)
        .modal(false)
        .filter(
            ashpd::desktop::file_chooser::FileFilter::new("Notes")
                .glob("*.apkg")
                .glob("*.csv")
                .glob("*.txt")
                .glob("*.tsv"),
        );
    let sent = request.send().await.map_err(|err| err.to_string())?;
    let files = match sent.response() {
        Ok(files) => files,
        Err(err) if portal_dismissed(&err) => return Ok(Vec::new()),
        Err(err) => return Err(err.to_string()),
    };
    let mut paths = Vec::new();
    for uri in files.uris() {
        paths.push(path_from_uri(uri)?);
    }
    Ok(paths)
}

fn portal_dismissed(err: &ashpd::Error) -> bool {
    matches!(err, ashpd::Error::Portal(ashpd::PortalError::Cancelled(_)))
        || err.to_string().to_ascii_lowercase().contains("cancelled")
}

fn path_from_uri(uri: &ashpd::Uri) -> Result<PathBuf, String> {
    let text = uri.as_str();
    let rest = text
        .strip_prefix("file:")
        .ok_or_else(|| format!("{text} is not a file"))?;
    let rest = rest
        .strip_prefix("//localhost")
        .or_else(|| rest.strip_prefix("//"))
        .unwrap_or(rest);
    let decoded = percent_decode(rest);
    if decoded.is_empty() {
        return Err(format!("{text} has no path"));
    }
    Ok(PathBuf::from(decoded))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closing_card_stays_a_card_until_the_window_is_gone() {
        let card = iced::window::Id::unique();
        let desk = iced::window::Id::unique();
        assert_eq!(pane_for(card, Some(card), None), Pane::Card);
        assert_eq!(pane_for(card, None, Some(card)), Pane::Card);
        assert_eq!(pane_for(desk, None, Some(card)), Pane::Desk);
    }

    #[test]
    fn closing_the_window_reaches_the_desk() {
        let id = iced::window::Id::unique();
        let event = iced::Event::Window(iced::window::Event::Closed);
        match listen(event, iced::event::Status::Ignored, id) {
            Some(Message::CloseRequested(got)) => assert_eq!(got, id),
            other => panic!("closed window was not a close message: {other:?}"),
        }
    }

    #[test]
    fn a_file_uri_becomes_a_path() {
        let plain = ashpd::Uri::parse("file:///home/x/notes.csv").unwrap();
        assert_eq!(
            path_from_uri(&plain).unwrap(),
            PathBuf::from("/home/x/notes.csv")
        );
        let spaced = ashpd::Uri::parse("file://localhost/home/x/my%20notes.txt").unwrap();
        assert_eq!(
            path_from_uri(&spaced).unwrap(),
            PathBuf::from("/home/x/my notes.txt")
        );
    }

    #[test]
    fn offset_and_local_minute() {
        assert_eq!(parse_offset("+0500"), Some(5 * 3600));
        assert_eq!(parse_offset("-0530"), Some(-(5 * 3600 + 30 * 60)));
        assert_eq!(
            review::local_minute(0, 5 * 3600).map(session::Minute::get),
            Some(300)
        );
        assert_eq!(
            review::local_minute(0, -5 * 3600).map(session::Minute::get),
            Some(19 * 60)
        );
    }

    #[test]
    fn pid_file_ignores_self_and_a_dead_process() {
        assert!(pid_busy(Some(4), 9, |_| true));
        assert!(!pid_busy(Some(9), 9, |_| true));
        assert!(!pid_busy(Some(4), 9, |_| false));
        assert_eq!(parse_pid("42\n"), Some(42));
    }

    #[test]
    fn clock_reads_minutes_since_midnight() {
        assert_eq!(clock(0), "00:00");
        assert_eq!(clock(540), "09:00");
        assert_eq!(clock(1080), "18:00");
        assert_eq!(clock(1439), "23:59");
        assert_eq!(clock(1440), "24:00");
        assert_eq!(clock(-5), "00:00");
    }

    #[test]
    fn every_states_the_gap() {
        assert_eq!(every(45), "Every 45 min");
        assert_eq!(every(1), "Every 1 min");
    }
}
