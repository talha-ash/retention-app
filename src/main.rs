//! Control card, and a due card in the corner you picked.

mod desk;
mod editor;
mod host;
mod library;
mod markdown;
mod pause;
mod review;
mod session;
mod smoke;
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

fn boot_stream() -> impl iced::futures::Stream<Item = Message> + Send + 'static {
    iced::stream::channel(1, async |mut sender| {
        let _ = sender.try_send(Message::Boot);
        std::future::pending::<()>().await;
    })
}

fn listen(event: iced::Event, _: iced::event::Status, id: iced::window::Id) -> Option<Message> {
    match event {
        iced::Event::Window(iced::window::Event::Opened { .. }) => Some(Message::Opened(id)),
        iced::Event::Window(iced::window::Event::CloseRequested) => {
            Some(Message::CloseRequested(id))
        }
        _ => None,
    }
}

const POPUP_SIZE: (u32, u32) = (652, 552);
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
    tray: tray::TrayHandle,
    opened_at: Option<Instant>,
    smoke_time: f32,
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
    NewDeck,
    SetInherit,
    OpenDraft,
    StartUp,
    StartDown,
    EndUp,
    EndDown,
    GapUp,
    GapDown,
    Import,
    ImportDeck,
    PlaceIn(String),
    Study,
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
    Libraries,
    Settings,
    Notes,
    NameChanged(String),
    SavePage,
    EditRoot(String),
    EditDeck(String),
    AskDelete,
    ConfirmDelete,
    CancelDelete,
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
        if let (Some(dir), Some(id)) = (data.as_ref(), chosen.as_ref()) {
            let _ = review.load(dir, id);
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
            tray,
            opened_at: None,
            smoke_time: 0.0,
        }
    }

    fn subscription(state: &Self) -> Subscription<Message> {
        let tick = iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick);
        let smoke = state
            .popup_id
            .is_some()
            .then(|| iced::time::every(Duration::from_millis(32)).map(|_| Message::Glow));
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
            },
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
                if let Some(start) = self.opened_at {
                    self.smoke_time = start.elapsed().as_secs_f32();
                }
                Task::none()
            }
            Message::Quit => iced::exit(),
            Message::NewRoot => {
                let follow = self.editor.new_root();
                self.follow(follow)
            }
            Message::NewDeck => {
                let follow = self.editor.new_deck();
                self.follow(follow)
            }
            Message::SetInherit => {
                self.editor.show_inherit();
                Task::none()
            }
            Message::OpenDraft => {
                self.editor.show_override();
                Task::none()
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
            Message::Import => {
                self.editor.aim_import(None);
                Task::perform(choose_files(), Message::FilesPicked)
            }
            Message::ImportDeck => {
                let deck = match self.editor.place() {
                    editor::Place::Inside(editor::Focus::Deck(name)) => Some(name.clone()),
                    _ => None,
                };
                self.editor.aim_import(deck);
                Task::perform(choose_files(), Message::FilesPicked)
            }
            Message::PlaceIn(deck) => {
                self.editor.place_in(deck);
                Task::none()
            }
            Message::Study => self.study_now(),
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
                let task = self.follow(follow);
                if follow == editor::Follow::Reload {
                    let today = self.shown_today();
                    let had = self.editor.status().to_string();
                    self.editor.set_status(format!(
                        "{had}\n{} new cards can show today",
                        today.can_show
                    ));
                }
                task
            }
            Message::CancelImport => {
                self.editor.cancel_import();
                Task::none()
            }
            Message::Export => {
                let follow = self.editor.export();
                self.follow(follow)
            }
            Message::Libraries => {
                self.editor.libraries();
                Task::none()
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
            Message::CloseRequested(id) => {
                if self.popup_id == Some(id) {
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
            let _ = self.review.load(&dir, "");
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
            review::Save::Done => self.dismiss(),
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
        self.smoke_time = 0.0;
        task
    }

    fn close_popup(&mut self) -> Task<Message> {
        self.opened_at = None;
        self.smoke_time = 0.0;
        match self.popup_id.take() {
            Some(id) => Task::done(Message::RemoveWindow(id)),
            None => Task::none(),
        }
    }

    fn view(&self, id: iced::window::Id) -> Element<'_, Message> {
        if self.popup_id == Some(id) {
            Stack::with_children([
                Shader::new(smoke::Smoke {
                    time: self.smoke_time,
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
        if self.popup_id == Some(id) {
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
                    if matches!(
                        before.phase(),
                        desk::Phase::Absent | desk::Phase::Hidden
                    ) {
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
                desk::DeskEffect::Exit => tasks.push(iced::exit()),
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
        let inside = matches!(self.editor.place(), editor::Place::Inside(_));
        let open = self.editor.catalog().open_id().map(str::to_string);
        let mut bar = Row::new()
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .width(Length::Fill)
            .push(text("Retention").size(20).color(FG))
            .push(bar_item(
                "Libraries",
                matches!(self.editor.place(), editor::Place::Libraries),
                Message::Libraries,
            ));
        for id in self.editor.catalog().root_ids() {
            let on = inside && open.as_deref() == Some(id.as_str());
            bar = bar.push(bar_item(id.clone(), on, Message::EditRoot(id.clone())));
        }
        bar = bar.push(bar_item(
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
        let open_here = matches!(self.editor.place(), editor::Place::Inside(_));
        let notes = matches!(self.editor.place(), editor::Place::Inside(editor::Focus::Notes));
        let deck_name = match self.editor.place() {
            editor::Place::Inside(editor::Focus::Deck(name)) => Some(name.clone()),
            _ => None,
        };
        let mut items = Column::new()
            .spacing(10)
            .height(Length::Fill)
            .width(Length::Fill);
        if open_here {
            for deck in self.editor.catalog().decks() {
                let on = deck_name.as_deref() == Some(deck.name.as_str());
                items = items.push(marked(
                    deck.name.clone(),
                    on,
                    Message::EditDeck(deck.name.clone()),
                ));
            }
            items = items.push(marked("Notes", notes, Message::Notes));
            items = items.push(wide("New deck", Message::NewDeck));
        } else {
            for id in self.editor.catalog().root_ids() {
                items = items.push(marked(id.clone(), false, Message::EditRoot(id.clone())));
            }
            items = items.push(wide("New library", Message::NewRoot));
        }
        items = items.push(Space::new().height(Length::Fill));
        items = items.push(wide("Quit", Message::Quit));
        container(items)
            .width(Length::Fixed(196.0))
            .height(Length::Fill)
            .padding(18)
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
            editor::Place::Libraries => "Each library has its own cards and schedule.",
            editor::Place::Inside(editor::Focus::Library) => {
                "Cards from this library appear between these times."
            }
            editor::Place::Inside(editor::Focus::Deck(_)) => {
                "Study these notes now, or import a file into this deck."
            }
            editor::Place::Inside(editor::Focus::Notes) => {
                "Import files here, or open a deck and import into that deck."
            }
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
        column![
            text_input("Name", self.editor.name())
                .on_input(Message::NameChanged)
                .padding(10)
                .size(16)
                .width(Length::Fill),
            self.schedule_editor(),
            wide("Save", Message::SavePage),
            self.delete_row(),
        ]
        .spacing(12)
        .width(Length::Fill)
        .into()
    }

    fn deck_page(&self) -> Element<'_, Message> {
        let name = match self.editor.place() {
            editor::Place::Inside(editor::Focus::Deck(name)) => name.clone(),
            _ => String::new(),
        };
        let mut body = column![
            self.note_list(Some(name.as_str())),
            wide("Study now", Message::Study),
            wide("Import into this deck", Message::ImportDeck),
            text_input("Name", self.editor.name())
                .on_input(Message::NameChanged)
                .padding(10)
                .size(16)
                .width(Length::Fill),
            row![
                marked(
                    "Library schedule",
                    !self.editor.hours().own(),
                    Message::SetInherit,
                ),
                marked(
                    "Its own schedule",
                    self.editor.hours().own(),
                    Message::OpenDraft,
                ),
            ]
            .spacing(8),
        ]
        .spacing(12)
        .width(Length::Fill);
        if self.editor.hours().own() {
            body = body.push(self.schedule_editor());
        }
        body.push(wide("Save", Message::SavePage))
            .push(self.delete_row())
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
        if self.review.blocks_corner() {
            self.editor.set_status("Cards are paused.");
            return Task::none();
        }
        let deck = match self.editor.place() {
            editor::Place::Inside(editor::Focus::Deck(name)) => Some(name.clone()),
            _ => None,
        };
        if self.review.study_now(deck.as_deref(), unix_now(), self.offset) {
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
        let today = self.shown_today();
        let mut list = Column::new().spacing(8).width(Length::Fill);
        list = list.push(
            text(format!(
                "{} of {} new cards shown today",
                today.count, today.ceiling
            ))
            .size(14)
            .color(FG),
        );
        list = list.push(text(format!("{} waiting", today.waiting)).size(14).color(MUTED));
        if today.unreadable {
            list = list.push(text("New-card count could not be read.").size(14).color(ACCENT));
        }
        list = list.push(self.note_list(None));
        list = list.push(wide("Study now", Message::Study));
        list = list.push(wide("Import", Message::Import));
        list = list.push(wide("Export notes", Message::Export));
        if let Some(draft) = self.editor.draft() {
            list = list.push(self.import_draft(draft));
        }
        list.into()
    }

    fn shown_today(&self) -> review::Today {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs() as i64)
            .unwrap_or(0);
        self.review.today(now, self.offset)
    }

    fn import_draft<'a>(&'a self, draft: &'a editor::ImportDraft) -> Element<'a, Message> {
        let mut body = Column::new().spacing(10).width(Length::Fill);
        if draft.sheets.iter().any(|sheet| !sheet) {
            let mut decks = Row::new().spacing(8);
            decks = decks.push(chip(
                "File's decks",
                draft.into_deck.is_none(),
                Message::PlaceIn(String::new()),
            ));
            for row in self.editor.catalog().decks() {
                let on = draft.into_deck.as_deref() == Some(row.name.as_str());
                decks = decks.push(chip(
                    row.name.as_str(),
                    on,
                    Message::PlaceIn(row.name.clone()),
                ));
            }
            body = body.push(decks);
        }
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
                        body = body.push(text(format!("{}: {reason}", file.name)).size(13).color(MUTED));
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
                    body = body.push(wide("Confirm", Message::ConfirmImport));
                }
            }
            Err(reason) => {
                body = body.push(text(reason).size(14).color(ACCENT));
            }
        }
        body.push(wide("Cancel", Message::CancelImport)).into()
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
        let deck = form.deck.clone().unwrap_or_default();
        let mut kinds = row![
            chip("From the file", form.notetype.is_none(), Message::FormKind(index, None)),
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
        let mut decks = Row::new().spacing(8);
        for name in self.editor.catalog().decks() {
            let picked = form.deck.as_deref() == Some(name.name.as_str());
            decks = decks.push(chip(
                name.name.as_str(),
                picked,
                Message::FormDeck(index, name.name.clone()),
            ));
        }
        column![
            row![
                chip("Tab", form.separator == Some('\t'), Message::FormSeparator(index, '\t')),
                chip("Comma", form.separator == Some(','), Message::FormSeparator(index, ',')),
                chip(
                    "Semicolon",
                    form.separator == Some(';'),
                    Message::FormSeparator(index, ';'),
                ),
            ]
            .spacing(8),
            kinds,
            decks,
            text_input("New deck", &deck)
                .on_input(move |value| Message::FormDeck(index, value))
                .padding(10)
                .size(14)
                .width(Length::Fill),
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
            wide("Run in background", Message::Background),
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
                wide(confirm, Message::ConfirmDelete),
                wide("Cancel", Message::CancelDelete),
            ]
            .spacing(8)
            .into()
        } else {
            wide(label, Message::AskDelete)
        }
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
            review::Card::Answer { prompt, answer } => column![
                reading(&[prompt.as_str(), answer.as_str()]),
                row![
                    card_button("Again", Message::Grade(retention_popup::Grade::Again)),
                    card_button("Hard", Message::Grade(retention_popup::Grade::Hard)),
                    card_button("Good", Message::Grade(retention_popup::Grade::Good)),
                    card_button("Easy", Message::Grade(retention_popup::Grade::Easy)),
                ]
                .spacing(8),
            ]
            .spacing(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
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

fn action(label: impl Into<String>, message: Message) -> Element<'static, Message> {
    button(text(label.into()).size(14).color(FG))
        .on_press(message)
        .padding([8, 12])
        .style(|_, status| control_style(false, status, 8.0))
        .into()
}

fn wide(label: impl Into<String>, message: Message) -> Element<'static, Message> {
    button(text(label.into()).size(14).color(FG))
        .on_press(message)
        .width(Length::Fill)
        .padding([8, 12])
        .style(|_, status| control_style(false, status, 8.0))
        .into()
}

fn marked(label: impl Into<String>, on: bool, message: Message) -> Element<'static, Message> {
    nav_button(label, on, message, Length::Fill)
}

fn bar_item(label: impl Into<String>, on: bool, message: Message) -> Element<'static, Message> {
    nav_button(label, on, message, Length::Shrink)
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
        assert_eq!(path_from_uri(&plain).unwrap(), PathBuf::from("/home/x/notes.csv"));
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
