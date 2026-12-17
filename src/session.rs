use retention_popup::Grade;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unix(i64);

impl Unix {
    pub const fn new(seconds: i64) -> Self {
        Self(seconds)
    }

    pub const fn get(self) -> i64 {
        self.0
    }

    fn saturating_add(self, gap: Gap) -> Self {
        Self(self.0.saturating_add(gap.seconds()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Gap(i64);

impl Gap {
    pub const fn from_seconds(seconds: i64) -> Option<Self> {
        if seconds < 0 {
            None
        } else {
            Some(Self(seconds))
        }
    }

    pub const fn seconds(self) -> i64 {
        self.0
    }
}

const MINUTES_PER_DAY: i32 = 24 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Minute(i32);

impl Minute {
    pub const fn new(minute: i32) -> Option<Self> {
        if minute >= 0 && minute < MINUTES_PER_DAY {
            Some(Self(minute))
        } else {
            None
        }
    }

    #[allow(dead_code)]
    pub const fn get(self) -> i32 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    start: i32,
    end: i32,
}

impl Window {
    pub const fn new(start: i32, end: i32) -> Option<Self> {
        if start < 0 || start >= end || end > MINUTES_PER_DAY {
            None
        } else {
            Some(Self { start, end })
        }
    }

    pub const fn contains(self, minute: Minute) -> bool {
        minute.0 >= self.start && minute.0 < self.end
    }

    pub const fn start(self) -> i32 {
        self.start
    }

    pub const fn end(self) -> i32 {
        self.end
    }

    pub(crate) fn earliest_in_window(self, unix: i64, offset: i64) -> i64 {
        let day = 86_400i64;
        let local = unix.saturating_add(offset);
        let sec = local.rem_euclid(day);
        let start = i64::from(self.start) * 60;
        let end = i64::from(self.end) * 60;
        if (start..end).contains(&sec) {
            return unix;
        }
        let day_start = local.saturating_sub(sec);
        let target = if sec < start {
            day_start.saturating_add(start)
        } else {
            day_start.saturating_add(day).saturating_add(start)
        };
        target.saturating_sub(offset)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CardOrd(i64);

impl CardOrd {
    pub const fn new(value: i64) -> Option<Self> {
        if value < 0 {
            None
        } else {
            Some(Self(value))
        }
    }

    pub const fn get(self) -> i64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    guid: Guid,
    ord: CardOrd,
    due_unix: Unix,
    opened_unix: Unix,
    last_grade: Option<Grade>,
}

impl Card {
    pub fn new(guid: Guid, ord: CardOrd, due_unix: Unix) -> Self {
        Self {
            guid,
            ord,
            due_unix,
            opened_unix: Unix::new(0),
            last_grade: None,
        }
    }

    pub fn with_opened(mut self, opened: Unix) -> Self {
        self.opened_unix = opened;
        self
    }

    pub fn with_grade(mut self, grade: Option<Grade>) -> Self {
        self.last_grade = grade;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Deck {
    name: DeckName,
    window: Window,
    gap: Gap,
    next_allowed: Unix,
    cards: Vec<Card>,
}

impl Deck {
    pub fn new(
        name: DeckName,
        window: Window,
        gap: Gap,
        next_allowed: Unix,
        cards: Vec<Card>,
    ) -> Option<Self> {
        if !distinct_cards(&cards) {
            return None;
        }
        Some(Self {
            name,
            window,
            gap,
            next_allowed,
            cards,
        })
    }
}

fn distinct_cards(cards: &[Card]) -> bool {
    cards.iter().enumerate().all(|(index, card)| {
        cards[index + 1..]
            .iter()
            .all(|other| other.guid != card.guid || other.ord != card.ord)
    })
}

fn loop_card(deck: &Deck) -> Option<&Card> {
    let mut best: Option<&Card> = None;
    for card in &deck.cards {
        if card.due_unix.get() == i64::MAX {
            continue;
        }
        let take = match best {
            None => true,
            Some(other) => {
                (&card.opened_unix, &card.guid, card.ord)
                    < (&other.opened_unix, &other.guid, other.ord)
            }
        };
        if take {
            best = Some(card);
        }
    }
    best
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedCard {
    pub deck: String,
    pub guid: String,
    pub ord: i64,
    pub due_unix: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    decks: Vec<Deck>,
}

impl Session {
    pub fn new(decks: Vec<Deck>) -> Option<Self> {
        let distinct = decks.iter().enumerate().all(|(index, deck)| {
            decks[index + 1..]
                .iter()
                .all(|other| other.name != deck.name)
        });
        if distinct {
            Some(Self { decks })
        } else {
            None
        }
    }

    pub fn pick(&self, now: Unix, minute: Minute) -> Option<Picked> {
        let mut best: Option<(&Deck, &Card)> = None;
        for deck in &self.decks {
            if !deck.window.contains(minute) {
                continue;
            }
            if now < deck.next_allowed {
                continue;
            }
            for card in &deck.cards {
                if card.due_unix > now {
                    continue;
                }
                let take = match best {
                    None => true,
                    Some((_, other)) => {
                        (&card.due_unix, &card.guid, card.ord)
                            < (&other.due_unix, &other.guid, other.ord)
                    }
                };
                if take {
                    best = Some((deck, card));
                }
            }
        }
        best.map(|(deck, card)| Picked {
            deck: deck.name.clone(),
            guid: card.guid.clone(),
            ord: card.ord,
            due_unix: card.due_unix,
        })
    }

    pub fn pick_loop(
        &self,
        now: Unix,
        minute: Minute,
        has_unseen: impl Fn(&str) -> bool,
    ) -> Option<Picked> {
        let mut best: Option<(&Deck, &Card)> = None;
        for deck in &self.decks {
            if has_unseen(deck.name.as_str()) {
                continue;
            }
            if !deck.window.contains(minute) || now < deck.next_allowed {
                continue;
            }
            let Some(card) = loop_card(deck) else {
                continue;
            };
            let take = match best {
                None => true,
                Some((_, other)) => {
                    (&card.opened_unix, &card.guid, card.ord)
                        < (&other.opened_unix, &other.guid, other.ord)
                }
            };
            if take {
                best = Some((deck, card));
            }
        }
        best.map(|(deck, card)| Picked {
            deck: deck.name.clone(),
            guid: card.guid.clone(),
            ord: card.ord,
            due_unix: card.due_unix,
        })
    }

    #[must_use]
    pub fn ensure_card(
        &mut self,
        deck: &DeckName,
        guid: &Guid,
        ord: CardOrd,
        due: Unix,
    ) -> bool {
        let Some(deck) = self.decks.iter_mut().find(|item| &item.name == deck) else {
            return false;
        };
        if deck
            .cards
            .iter()
            .any(|card| &card.guid == guid && card.ord == ord)
        {
            return true;
        }
        deck.cards.push(Card::new(guid.clone(), ord, due));
        true
    }

    #[must_use]
    pub fn answer(
        &mut self,
        deck: &DeckName,
        guid: &Guid,
        ord: CardOrd,
        review: Review,
        move_gap: bool,
    ) -> bool {
        let Some(index) = self.decks.iter().position(|item| &item.name == deck) else {
            return false;
        };
        let next_allowed = review.now.saturating_add(self.decks[index].gap);
        let Some(card_at) = self.decks[index]
            .cards
            .iter()
            .position(|card| &card.guid == guid && card.ord == ord)
        else {
            return false;
        };
        let card = &mut self.decks[index].cards[card_at];
        card.due_unix = review.due_unix;
        card.opened_unix = review.now;
        card.last_grade = Some(review.grade);
        if move_gap {
            self.decks[index].next_allowed = next_allowed;
        }
        true
    }

    #[must_use]
    pub fn set_due_unix(
        &mut self,
        deck: &DeckName,
        guid: &Guid,
        ord: CardOrd,
        due: Unix,
    ) -> bool {
        let Some(index) = self.decks.iter().position(|item| &item.name == deck) else {
            return false;
        };
        let Some(card) = self.decks[index]
            .cards
            .iter_mut()
            .find(|card| &card.guid == guid && card.ord == ord)
        else {
            return false;
        };
        card.due_unix = due;
        true
    }

    pub fn arm_gaps(&mut self, decks: &[DeckName], now: Unix) {
        for name in decks {
            let Some(index) = self.decks.iter().position(|item| &item.name == name) else {
                continue;
            };
            let gap = self.decks[index].gap;
            self.decks[index].next_allowed = now.saturating_add(gap);
        }
    }

    pub fn list(&self) -> Vec<ListedCard> {
        let mut cards = Vec::new();
        for deck in &self.decks {
            for card in &deck.cards {
                cards.push(ListedCard {
                    deck: deck.name.as_str().to_string(),
                    guid: card.guid.as_str().to_string(),
                    ord: card.ord.get(),
                    due_unix: card.due_unix.get(),
                });
            }
        }
        cards
    }

    pub fn next_allowed(&self, deck: &DeckName) -> Option<Unix> {
        self.decks
            .iter()
            .find(|item| &item.name == deck)
            .map(|item| item.next_allowed)
    }

    #[allow(dead_code)]
    pub fn due_unix(&self, deck: &DeckName, guid: &Guid, ord: CardOrd) -> Option<Unix> {
        self.card(deck, guid, ord).map(|card| card.due_unix)
    }

    #[allow(dead_code)]
    pub fn last_grade(&self, deck: &DeckName, guid: &Guid, ord: CardOrd) -> Option<Grade> {
        self.card(deck, guid, ord).and_then(|card| card.last_grade)
    }

    pub fn clocks(&self) -> Vec<DeckClock> {
        self.decks
            .iter()
            .map(|deck| DeckClock {
                name: deck.name.as_str().to_string(),
                start: deck.window.start(),
                end: deck.window.end(),
                gap_secs: deck.gap.seconds(),
                next_allowed: deck.next_allowed.get(),
            })
            .collect()
    }

    pub fn loop_show(&self, deck: &str, now: i64, offset: i64) -> Option<NextShow> {
        let deck = self.decks.iter().find(|item| item.name.as_str() == deck)?;
        let card = loop_card(deck)?;
        let ready = now.max(deck.next_allowed.get());
        let at = deck.window.earliest_in_window(ready, offset);
        Some(NextShow {
            guid: card.guid.as_str().to_string(),
            ord: card.ord.get(),
            at: Unix::new(at),
        })
    }

    #[allow(dead_code)]
    fn card(&self, deck: &DeckName, guid: &Guid, ord: CardOrd) -> Option<&Card> {
        self.decks
            .iter()
            .find(|item| &item.name == deck)
            .and_then(|item| {
                item.cards
                    .iter()
                    .find(|card| &card.guid == guid && card.ord == ord)
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckClock {
    pub name: String,
    pub start: i32,
    pub end: i32,
    pub gap_secs: i64,
    pub next_allowed: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextShow {
    pub guid: String,
    pub ord: i64,
    pub at: Unix,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    pub deck: DeckName,
    pub guid: Guid,
    pub ord: CardOrd,
    pub due_unix: Unix,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Review {
    pub grade: Grade,
    pub now: Unix,
    pub due_unix: Unix,
}

#[cfg(test)]
mod tests {
    use retention_popup::Grade;

    use super::*;

    const NOW: i64 = 1_700_000_000;

    fn open_day() -> Window {
        Window::new(9 * 60, 18 * 60).expect("window")
    }

    fn minute_at(minute: i32) -> Minute {
        Minute::new(minute).expect("minute")
    }

    fn deck_with(name: &str, guid: &str, ord: i64, gap_secs: i64, due: i64) -> Deck {
        Deck::new(
            DeckName::new(name).expect("deck"),
            open_day(),
            Gap::from_seconds(gap_secs).expect("gap"),
            Unix::new(0),
            vec![Card::new(
                Guid::new(guid).expect("guid"),
                CardOrd::new(ord).expect("ord"),
                Unix::new(due),
            )],
        )
        .expect("cards")
    }

    fn named(name: &str) -> DeckName {
        DeckName::new(name).expect("deck")
    }

    fn guid(value: &str) -> Guid {
        Guid::new(value).expect("guid")
    }

    fn ord(value: i64) -> CardOrd {
        CardOrd::new(value).expect("ord")
    }

    #[test]
    fn again_moves_next_allowed_by_the_gap() {
        for gap_secs in [5, 2700] {
            let focus = named("focus");
            let other = named("other");
            let card = guid("card");
            let card_ord = ord(0);
            let mut session = Session::new(vec![
                deck_with("focus", "card", 0, gap_secs, 0),
                deck_with("other", "else", 0, 5, 0),
            ])
            .expect("session");
            let applied = session.answer(
                &focus,
                &card,
                card_ord,
                Review {
                    grade: Grade::Again,
                    now: Unix::new(NOW),
                    due_unix: Unix::new(NOW + 3),
                },
                true,
            );
            assert!(applied);
            assert_eq!(
                session.next_allowed(&focus),
                Some(Unix::new(NOW + gap_secs))
            );
            assert_eq!(session.next_allowed(&other), Some(Unix::new(0)));
            assert_eq!(
                session.due_unix(&focus, &card, card_ord),
                Some(Unix::new(NOW + 3))
            );
            assert_eq!(
                session.last_grade(&focus, &card, card_ord),
                Some(Grade::Again)
            );
        }
    }

    #[test]
    fn one_card_when_two_decks_are_ready() {
        let now = Unix::new(1_000);
        let minute = minute_at(10 * 60);

        let earlier_due = Session::new(vec![
            deck_with("first", "a", 0, 5, 50),
            deck_with("second", "m", 0, 5, 0),
        ])
        .expect("session");
        assert_eq!(
            earlier_due.pick(now, minute),
            Some(Picked {
                deck: named("second"),
                guid: guid("m"),
                ord: ord(0),
                due_unix: Unix::new(0),
            })
        );

        let guid_tie = Session::new(vec![
            deck_with("first", "b", 0, 5, 10),
            deck_with("second", "a", 0, 5, 10),
        ])
        .expect("session");
        assert_eq!(
            guid_tie.pick(now, minute),
            Some(Picked {
                deck: named("second"),
                guid: guid("a"),
                ord: ord(0),
                due_unix: Unix::new(10),
            })
        );

        let ord_tie = Session::new(vec![
            deck_with("first", "a", 2, 5, 10),
            deck_with("second", "a", 0, 5, 10),
        ])
        .expect("session");
        assert_eq!(
            ord_tie.pick(now, minute),
            Some(Picked {
                deck: named("second"),
                guid: guid("a"),
                ord: ord(0),
                due_unix: Unix::new(10),
            })
        );
    }

    #[test]
    fn hidden_inside_the_gap() {
        let deck = named("focus");
        let card = guid("card");
        let card_ord = ord(0);
        let minute = minute_at(10 * 60);
        let mut session = Session::new(vec![deck_with("focus", "card", 0, 5, 0)]).expect("session");
        assert_eq!(
            session.pick(Unix::new(NOW), minute).expect("due").guid,
            card
        );
        assert!(session.answer(
            &deck,
            &card,
            card_ord,
            Review {
                grade: Grade::Again,
                now: Unix::new(NOW),
                due_unix: Unix::new(NOW + 3),
            },
            true,
        ));
        let hidden_at = NOW + 3;
        assert!(
            session
                .due_unix(&deck, &card, card_ord)
                .expect("stored due")
                .get()
                <= hidden_at
        );
        assert_eq!(session.pick(Unix::new(hidden_at), minute), None);
        assert_eq!(
            session
                .pick(Unix::new(NOW + 5), minute)
                .expect("after gap")
                .guid,
            card
        );
    }

    #[test]
    fn deck_outside_its_window_contributes_nothing() {
        let session = Session::new(vec![deck_with("focus", "card", 0, 5, 0)]).expect("session");
        let now = Unix::new(1_000);
        assert_eq!(session.pick(now, minute_at(8 * 60)), None);
        assert!(session.pick(now, minute_at(9 * 60)).is_some());
        assert_eq!(session.pick(now, minute_at(18 * 60)), None);
    }

    #[test]
    fn rejects_values_that_are_not_a_session() {
        assert!(Guid::new("").is_none());
        assert!(DeckName::new("").is_none());
        assert!(CardOrd::new(-1).is_none());
        assert!(Gap::from_seconds(-1).is_none());
        assert!(Gap::from_seconds(0).is_some());
        assert!(Minute::new(-1).is_none());
        assert!(Minute::new(24 * 60).is_none());
        assert!(Minute::new(0).is_some());
        assert!(Window::new(18 * 60, 9 * 60).is_none());
        assert!(Window::new(0, 24 * 60).is_some());
        assert!(Window::new(0, 24 * 60 + 1).is_none());

        let shared = Guid::new("a").expect("guid");
        let duplicate_cards = Deck::new(
            named("focus"),
            open_day(),
            Gap::from_seconds(5).expect("gap"),
            Unix::new(0),
            vec![
                Card::new(shared.clone(), ord(0), Unix::new(0)),
                Card::new(shared.clone(), ord(0), Unix::new(1)),
            ],
        );
        assert!(duplicate_cards.is_none());

        let two_ords = Deck::new(
            named("focus"),
            open_day(),
            Gap::from_seconds(5).expect("gap"),
            Unix::new(0),
            vec![
                Card::new(shared.clone(), ord(0), Unix::new(0)),
                Card::new(shared, ord(1), Unix::new(0)),
            ],
        )
        .expect("two cards of one note");
        let same_name = deck_with("focus", "else", 0, 5, 0);
        assert!(Session::new(vec![two_ords, same_name]).is_none());
    }

    #[test]
    fn queue_answers_leave_the_gap_until_arm_gaps() {
        let focus = named("focus");
        let other = named("other");
        let mut session = Session::new(vec![
            deck_with("focus", "card", 0, 45, 0),
            deck_with("other", "else", 0, 90, 0),
        ])
        .expect("session");
        let review = |due| Review {
            grade: Grade::Good,
            now: Unix::new(NOW),
            due_unix: Unix::new(due),
        };
        assert!(session.answer(&focus, &guid("card"), ord(0), review(NOW + 3), false));
        assert!(session.answer(&other, &guid("else"), ord(0), review(NOW + 4), false));
        assert_eq!(session.next_allowed(&focus), Some(Unix::new(0)));
        assert_eq!(session.next_allowed(&other), Some(Unix::new(0)));
        session.arm_gaps(&[focus.clone(), other.clone()], Unix::new(NOW));
        assert_eq!(session.next_allowed(&focus), Some(Unix::new(NOW + 45)));
        assert_eq!(session.next_allowed(&other), Some(Unix::new(NOW + 90)));
        assert_eq!(
            session.last_grade(&focus, &guid("card"), ord(0)),
            Some(Grade::Good)
        );
        assert!(session.set_due_unix(&focus, &guid("card"), ord(0), Unix::new(NOW + 86_400)));
        assert_eq!(
            session.last_grade(&focus, &guid("card"), ord(0)),
            Some(Grade::Good)
        );
        assert_eq!(
            session.due_unix(&focus, &guid("card"), ord(0)),
            Some(Unix::new(NOW + 86_400))
        );
    }
}
