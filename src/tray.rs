//! StatusNotifierItem for the Omarchy top bar. The tray thread never sees [`crate::desk::Desk`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use iced::Subscription;
use iced::futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use iced::futures::{SinkExt, Stream};
use ksni::blocking::TrayMethods;
use ksni::menu::StandardItem;
use ksni::{Category, MenuItem, Status, ToolTip, Tray};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    Open,
    Quit,
    Pause,
    Resume,
    ReviewNow,
    ShowTomorrow,
    AskNow,
    Search,
    DeckStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coming {
    pub deck: String,
    pub prompt: String,
    pub in_secs: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Face {
    Running { coming: Vec<Coming> },
    Paused,
    Asking { count: usize, library: String },
}

#[derive(Clone)]
pub struct TrayHandle {
    shared: Arc<Shared>,
}

struct Shared {
    ready: AtomicBool,
    events: Mutex<Option<UnboundedReceiver<TrayEvent>>>,
    faces: std::sync::mpsc::Sender<Face>,
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

impl TrayHandle {
    pub fn start() -> Self {
        let shared = SHARED.get_or_init(spawn_shared).clone();
        Self { shared }
    }

    pub fn ready(&self) -> bool {
        self.shared.ready.load(Ordering::Acquire)
    }

    pub fn set_face(&self, face: Face) {
        let _ = self.shared.faces.send(face);
    }
}

pub fn subscription() -> Subscription<TrayEvent> {
    Subscription::run(event_stream)
}

fn event_stream() -> impl Stream<Item = TrayEvent> + Send + 'static {
    iced::stream::channel(8, async |mut sender| {
        let events = SHARED
            .get()
            .and_then(|shared| shared.events.lock().expect("tray events").take());
        let Some(mut events) = events else {
            std::future::pending::<()>().await;
            return;
        };
        while let Some(event) = iced::futures::StreamExt::next(&mut events).await {
            if sender.send(event).await.is_err() {
                break;
            }
        }
        std::future::pending::<()>().await;
    })
}

fn spawn_shared() -> Arc<Shared> {
    let (events_tx, events_rx) = mpsc::unbounded();
    let (faces_tx, faces_rx) = std::sync::mpsc::channel();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let shared = Arc::new(Shared {
        ready: AtomicBool::new(false),
        events: Mutex::new(Some(events_rx)),
        faces: faces_tx,
    });
    let thread_shared = Arc::clone(&shared);
    let spawned = std::thread::Builder::new()
        .name("retention-tray".into())
        .spawn(move || serve(thread_shared, events_tx, faces_rx, started_tx));
    if spawned.is_ok() {
        let _ = started_rx.recv().unwrap_or(false);
    }
    shared
}

fn serve(
    shared: Arc<Shared>,
    events: UnboundedSender<TrayEvent>,
    faces: std::sync::mpsc::Receiver<Face>,
    started: std::sync::mpsc::Sender<bool>,
) {
    // The shell's tray host can come up after this process. Stay registered
    // and attach when the watcher appears, instead of exiting at login.
    let handle = match (RetentionTray {
        events,
        face: Face::Running { coming: Vec::new() },
    })
    .assume_sni_available(true)
    .spawn()
    {
        Ok(handle) => handle,
        Err(err) => {
            eprintln!("tray spawn failed: {err}");
            let _ = started.send(false);
            return;
        }
    };
    shared.ready.store(true, Ordering::Release);
    let _ = started.send(true);
    // The service runs on ksni's runtime. Apply face updates on this thread.
    while let Ok(face) = faces.recv() {
        handle.update(|tray| tray.face = face);
    }
}

struct RetentionTray {
    events: UnboundedSender<TrayEvent>,
    face: Face,
}

impl RetentionTray {
    fn emit(&mut self, event: TrayEvent) {
        let _ = self.events.unbounded_send(event);
    }
}

impl Tray for RetentionTray {
    fn id(&self) -> String {
        "retention-popup".into()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.emit(TrayEvent::Open);
    }

    fn category(&self) -> Category {
        Category::ApplicationStatus
    }

    fn title(&self) -> String {
        "Retention".into()
    }

    fn status(&self) -> Status {
        // Omarchy's bar skips Passive items, so an idle item never appears.
        Status::Active
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![disk()]
    }

    fn tool_tip(&self) -> ToolTip {
        let description = match self.face {
            Face::Running { .. } => "Open, pause, or quit",
            Face::Paused | Face::Asking { .. } => "Cards are paused",
        };
        ToolTip {
            title: self.title(),
            description: description.into(),
            ..ToolTip::default()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut items = Vec::new();
        if let Face::Running { coming } = &self.face {
            items.push(disabled("Coming Card Status".into()));
            if coming.is_empty() {
                items.push(disabled("No card coming".into()));
            } else {
                for card in coming {
                    items.push(disabled(coming_text(card)));
                }
            }
            items.push(MenuItem::Separator);
        }
        items.push(item("Open", TrayEvent::Open));
        items.push(item("Ask now", TrayEvent::AskNow));
        items.push(item("Search", TrayEvent::Search));
        items.push(item("Deck status", TrayEvent::DeckStatus));
        match &self.face {
            Face::Running { .. } => items.push(item("Pause", TrayEvent::Pause)),
            Face::Paused => items.push(item("Resume", TrayEvent::Resume)),
            Face::Asking { count, library } => {
                items.push(item(
                    &format!("Review {count} cards from {library} now"),
                    TrayEvent::ReviewNow,
                ));
                items.push(item(
                    &format!(
                        "Show {count} cards from {library} tomorrow without changing how well they are remembered"
                    ),
                    TrayEvent::ShowTomorrow,
                ));
                items.push(item("Pause", TrayEvent::Pause));
            }
        }
        items.push(item("Quit", TrayEvent::Quit));
        items
    }
}

fn item(label: &str, event: TrayEvent) -> MenuItem<RetentionTray> {
    StandardItem {
        label: label.into(),
        activate: Box::new(move |tray: &mut RetentionTray| tray.emit(event)),
        ..StandardItem::default()
    }
    .into()
}

fn disabled(label: String) -> MenuItem<RetentionTray> {
    StandardItem {
        label,
        enabled: false,
        activate: Box::new(|_tray| {}),
        ..StandardItem::default()
    }
    .into()
}

fn coming_text(item: &Coming) -> String {
    let deck = if item.deck.chars().count() <= 8 {
        item.deck.clone()
    } else {
        let mut short: String = item.deck.chars().take(7).collect();
        short.push('…');
        short
    };
    format!("{} · {deck}", wait_label(item.in_secs))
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

fn disk() -> ksni::Icon {
    const SIZE: i32 = 22;
    let mut data = vec![0; (SIZE * SIZE * 4) as usize];
    let radius = SIZE as f32 / 2.0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f32 + 0.5 - radius;
            let dy = y as f32 + 0.5 - radius;
            if dx * dx + dy * dy > radius * radius {
                continue;
            }
            let at = ((y * SIZE + x) * 4) as usize;
            // ARGB32, network byte order. ksni's Icon example rotates RGBA to this order.
            data[at] = 255;
            data[at + 1] = 110;
            data[at + 2] = 158;
            data[at + 3] = 235;
        }
    }
    ksni::Icon {
        width: SIZE,
        height: SIZE,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(icon: &ksni::Icon, x: i32, y: i32) -> [u8; 4] {
        let at = ((y * icon.width + x) * 4) as usize;
        icon.data[at..at + 4].try_into().expect("pixel")
    }

    #[test]
    fn disk_is_opaque_inside_and_clear_outside() {
        let icon = disk();
        assert_eq!((icon.width, icon.height), (22, 22));
        assert_eq!(icon.data.len(), 22 * 22 * 4);
        assert_eq!(pixel(&icon, 11, 11), [255, 110, 158, 235]);
        assert_eq!(pixel(&icon, 10, 10), [255, 110, 158, 235]);
        assert_eq!(pixel(&icon, 0, 11), [255, 110, 158, 235]);
        assert_eq!(pixel(&icon, 0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel(&icon, 21, 21), [0, 0, 0, 0]);
    }

    #[test]
    fn left_click_opens_and_the_menu_quits() {
        let (tx, mut rx) = mpsc::unbounded();
        let mut tray = RetentionTray {
            events: tx,
            face: Face::Running { coming: Vec::new() },
        };
        assert_eq!(tray.id(), "retention-popup");
        assert_eq!(tray.title(), "Retention");
        assert_eq!(tray.category(), Category::ApplicationStatus);
        assert_eq!(tray.status(), Status::Active);
        assert_eq!(tray.tool_tip().title, "Retention");
        assert_eq!(tray.tool_tip().description, "Open, pause, or quit");
        assert_eq!(tray.icon_pixmap().len(), 1);

        tray.activate(0, 0);
        assert_eq!(rx.try_recv(), Ok(TrayEvent::Open));

        assert_running_menu(&mut tray, &mut rx, &[]);
    }

    fn coming(deck: &str, prompt: &str, in_secs: i64) -> Coming {
        Coming {
            deck: deck.into(),
            prompt: prompt.into(),
            in_secs,
        }
    }

    #[test]
    fn running_menu_lists_status_then_cards_then_actions() {
        let (tx, mut rx) = mpsc::unbounded();
        let mut tray = RetentionTray {
            events: tx,
            face: Face::Running {
                coming: vec![
                    coming("Spanish", "hablar", 65),
                    coming("English Phrases", "give up\n\nPhrasal verb", 571),
                    coming("French", "parler", 60),
                    coming("German", "sprechen", 0),
                ],
            },
        };
        assert_eq!(tray.tool_tip().title, "Retention");
        assert_eq!(tray.tool_tip().description, "Open, pause, or quit");
        assert_running_menu(
            &mut tray,
            &mut rx,
            &[
                "1 min 5 sec · Spanish",
                "9 min 31 sec · English…",
                "1 min · French",
                "due now · German",
            ],
        );

        tray.face = Face::Running {
            coming: vec![coming("Spanish", "hablar", 3661)],
        };
        assert_eq!(tray.tool_tip().title, "Retention");
        assert_eq!(tray.tool_tip().description, "Open, pause, or quit");
        assert_running_menu(&mut tray, &mut rx, &["1 hr 1 min · Spanish"]);

        tray.face = Face::Running {
            coming: vec![coming("Spanish", "hablar", 3631)],
        };
        assert_eq!(tray.tool_tip().title, "Retention");
        assert_running_menu(&mut tray, &mut rx, &["1 hr · Spanish"]);
    }

    #[test]
    fn paused_and_asking_faces_name_the_hold() {
        let (tx, mut rx) = mpsc::unbounded();
        let mut tray = RetentionTray {
            events: tx,
            face: Face::Paused,
        };
        assert_eq!(tray.status(), Status::Active);
        assert_eq!(tray.tool_tip().title, "Retention");
        assert_eq!(tray.tool_tip().description, "Cards are paused");
        assert_eq!(
            activate_labels(&mut tray),
            vec!["Open", "Ask now", "Search", "Deck status", "Resume", "Quit"]
        );
        assert_eq!(rx.try_recv(), Ok(TrayEvent::Open));
        assert_eq!(rx.try_recv(), Ok(TrayEvent::AskNow));
        assert_eq!(rx.try_recv(), Ok(TrayEvent::Search));
        assert_eq!(rx.try_recv(), Ok(TrayEvent::DeckStatus));
        assert_eq!(rx.try_recv(), Ok(TrayEvent::Resume));
        assert_eq!(rx.try_recv(), Ok(TrayEvent::Quit));

        tray.face = Face::Asking {
            count: 2,
            library: "fixture".into(),
        };
        assert_eq!(tray.tool_tip().title, "Retention");
        assert_eq!(tray.tool_tip().description, "Cards are paused");
        assert_eq!(
            activate_labels(&mut tray),
            vec![
                "Open",
                "Ask now",
                "Search",
                "Deck status",
                "Review 2 cards from fixture now",
                "Show 2 cards from fixture tomorrow without changing how well they are remembered",
                "Pause",
                "Quit",
            ]
        );
        assert_eq!(rx.try_recv(), Ok(TrayEvent::Open));
        assert_eq!(rx.try_recv(), Ok(TrayEvent::AskNow));
        assert_eq!(rx.try_recv(), Ok(TrayEvent::Search));
        assert_eq!(rx.try_recv(), Ok(TrayEvent::DeckStatus));
        assert_eq!(rx.try_recv(), Ok(TrayEvent::ReviewNow));
        assert_eq!(rx.try_recv(), Ok(TrayEvent::ShowTomorrow));
        assert_eq!(rx.try_recv(), Ok(TrayEvent::Pause));
        assert_eq!(rx.try_recv(), Ok(TrayEvent::Quit));
        tray.activate(1, 1);
        assert_eq!(rx.try_recv(), Ok(TrayEvent::Open));
    }

    fn assert_running_menu(
        tray: &mut RetentionTray,
        rx: &mut UnboundedReceiver<TrayEvent>,
        cards: &[&str],
    ) {
        let menu = tray.menu();
        let status = 1;
        let cards_or_empty = if cards.is_empty() { 1 } else { cards.len() };
        let separator = 1;
        let actions = 6;
        assert_eq!(menu.len(), status + cards_or_empty + separator + actions);
        let mut next = 0;
        assert_disabled(tray, rx, &menu[next], "Coming Card Status");
        next += 1;
        if cards.is_empty() {
            assert_disabled(tray, rx, &menu[next], "No card coming");
            next += 1;
        } else {
            for label in cards {
                assert_disabled(tray, rx, &menu[next], label);
                next += 1;
            }
        }
        assert!(matches!(menu[next], MenuItem::Separator));
        next += 1;
        assert_enabled(tray, rx, &menu[next], "Open", TrayEvent::Open);
        next += 1;
        assert_enabled(tray, rx, &menu[next], "Ask now", TrayEvent::AskNow);
        next += 1;
        assert_enabled(tray, rx, &menu[next], "Search", TrayEvent::Search);
        next += 1;
        assert_enabled(tray, rx, &menu[next], "Deck status", TrayEvent::DeckStatus);
        next += 1;
        assert_enabled(tray, rx, &menu[next], "Pause", TrayEvent::Pause);
        next += 1;
        assert_enabled(tray, rx, &menu[next], "Quit", TrayEvent::Quit);
        assert!(rx.try_recv().is_err());
    }

    fn assert_disabled(
        tray: &mut RetentionTray,
        rx: &mut UnboundedReceiver<TrayEvent>,
        item: &MenuItem<RetentionTray>,
        label: &str,
    ) {
        let MenuItem::Standard(row) = item else {
            panic!("standard item");
        };
        assert!(!row.enabled);
        assert_eq!(row.label, label);
        assert!(!row.label.contains('\n') && !row.label.contains('\r'));
        (row.activate)(tray);
        assert!(rx.try_recv().is_err());
    }

    fn assert_enabled(
        tray: &mut RetentionTray,
        rx: &mut UnboundedReceiver<TrayEvent>,
        item: &MenuItem<RetentionTray>,
        label: &str,
        event: TrayEvent,
    ) {
        let MenuItem::Standard(row) = item else {
            panic!("standard item");
        };
        assert!(row.enabled);
        assert_eq!(row.label, label);
        (row.activate)(tray);
        assert_eq!(rx.try_recv(), Ok(event));
    }

    fn activate_labels(tray: &mut RetentionTray) -> Vec<String> {
        tray.menu()
            .into_iter()
            .map(|item| {
                let MenuItem::Standard(item) = item else {
                    panic!("standard item");
                };
                (item.activate)(tray);
                item.label
            })
            .collect()
    }
}
