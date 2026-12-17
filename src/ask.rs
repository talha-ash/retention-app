//! A sitting asks or searches cards outside the schedule. It does not grade.

use retention_popup::Grade;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GradePick {
    Any,
    Again,
    Hard,
    Good,
    Easy,
    New,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListedCard {
    pub root: String,
    pub deck: String,
    pub prompt: String,
    pub answer: String,
    pub grade: Option<Grade>,
}

#[derive(Debug)]
pub enum Sitting {
    Closed,
    AskForm {
        count: String,
        from: String,
        to: String,
        filter: GradePick,
    },
    Asking {
        cards: Vec<ListedCard>,
        index: usize,
    },
    Search {
        query: String,
        open: Vec<String>,
    },
}

/// How much of a long back is shown before More.
const BACK_PREVIEW: usize = 160;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackFold {
    Whole(String),
    Folded(String),
    Open(String),
}

impl Sitting {
    pub fn ask_form() -> Self {
        Self::AskForm {
            count: String::new(),
            from: String::new(),
            to: String::new(),
            filter: GradePick::Any,
        }
    }

    pub fn is_open(&self) -> bool {
        !matches!(self, Self::Closed)
    }

    pub fn set_count(&mut self, value: String) {
        if let Self::AskForm { count, .. } = self {
            *count = value;
        }
    }

    pub fn set_from(&mut self, value: String) {
        if let Self::AskForm { from, .. } = self {
            *from = value;
        }
    }

    pub fn set_to(&mut self, value: String) {
        if let Self::AskForm { to, .. } = self {
            *to = value;
        }
    }

    pub fn set_filter(&mut self, value: GradePick) {
        if let Self::AskForm { filter, .. } = self {
            *filter = value;
        }
    }

    pub fn set_query(&mut self, value: String) {
        if let Self::Search { query, .. } = self {
            *query = value;
        }
    }

    pub fn toggle_open(&mut self, key: String) {
        if let Self::Search { open, .. } = self {
            if let Some(at) = open.iter().position(|item| item == &key) {
                open.remove(at);
            } else {
                open.push(key);
            }
        }
    }

    /// Builds the queue from the current form. A bad count or range leaves the form in place.
    pub fn start(&mut self, library: &[ListedCard]) -> Result<(), String> {
        let (count, from, to, filter) = match self {
            Self::AskForm {
                count,
                from,
                to,
                filter,
            } => (count.clone(), from.clone(), to.clone(), *filter),
            _ => return Ok(()),
        };
        let cards = select(library, filter, &count, &from, &to)?;
        *self = Self::Asking { cards, index: 0 };
        Ok(())
    }

    /// Advances one card. The last step closes the sitting and returns true.
    pub fn advance(&mut self) -> bool {
        match self {
            Self::Asking { cards, index } => {
                if *index + 1 >= cards.len() {
                    *self = Self::Closed;
                    true
                } else {
                    *index += 1;
                    false
                }
            }
            _ => false,
        }
    }
}

pub fn matched(cards: &[ListedCard], filter: GradePick) -> usize {
    cards.iter().filter(|card| keep(card, filter)).count()
}

pub fn card_key(card: &ListedCard) -> String {
    format!("{}\u{1}{}\u{1}{}", card.root, card.deck, card.prompt)
}

/// A short back is the whole text. A long back is a wrapped preview until it is opened.
pub fn fold_back(answer: &str, open: bool) -> BackFold {
    if answer.chars().count() <= BACK_PREVIEW {
        return BackFold::Whole(answer.to_string());
    }
    if open {
        return BackFold::Open(answer.to_string());
    }
    let head: Vec<char> = answer.chars().take(BACK_PREVIEW).collect();
    let cut = head
        .iter()
        .rposition(|glyph| glyph.is_whitespace())
        .filter(|at| *at > BACK_PREVIEW / 2)
        .unwrap_or(head.len());
    let mut shown: String = head.into_iter().take(cut).collect();
    shown.push('…');
    BackFold::Folded(shown)
}

pub fn search<'a>(cards: &'a [ListedCard], query: &str) -> Vec<&'a ListedCard> {
    if query.is_empty() {
        return Vec::new();
    }
    let needle = query.to_lowercase();
    cards
        .iter()
        .filter(|card| {
            card.prompt.to_lowercase().contains(&needle)
                || card.answer.to_lowercase().contains(&needle)
        })
        .collect()
}

/// Filters, then takes a 1-based inclusive range, then caps the length.
/// Keeps the caller's order. The snapshot is already library order.
pub fn select(
    cards: &[ListedCard],
    filter: GradePick,
    count: &str,
    from: &str,
    to: &str,
) -> Result<Vec<ListedCard>, String> {
    let chosen: Vec<ListedCard> = cards
        .iter()
        .filter(|card| keep(card, filter))
        .cloned()
        .collect();
    let ranged = slice_range(&chosen, from, to)?;
    let limited = take_count(ranged, count)?;
    if limited.is_empty() {
        return Err("No cards in that range.".into());
    }
    Ok(limited)
}

fn keep(card: &ListedCard, filter: GradePick) -> bool {
    match filter {
        GradePick::Any => true,
        GradePick::New => card.grade.is_none(),
        GradePick::Again => card.grade == Some(Grade::Again),
        GradePick::Hard => card.grade == Some(Grade::Hard),
        GradePick::Good => card.grade == Some(Grade::Good),
        GradePick::Easy => card.grade == Some(Grade::Easy),
    }
}

fn slice_range(cards: &[ListedCard], from: &str, to: &str) -> Result<Vec<ListedCard>, String> {
    let from = from.trim();
    let to = to.trim();
    if from.is_empty() && to.is_empty() {
        return Ok(cards.to_vec());
    }
    if from.is_empty() || to.is_empty() {
        return Err("Enter both from and to.".into());
    }
    let start = parse_position(from)?;
    let end = parse_position(to)?;
    if start > end {
        return Err("From is after to.".into());
    }
    if start > cards.len() {
        return Err("No cards in that range.".into());
    }
    let last = end.min(cards.len());
    Ok(cards[start - 1..last].to_vec())
}

fn parse_position(text: &str) -> Result<usize, String> {
    let value: usize = text
        .parse()
        .map_err(|_| String::from("From and to start at 1."))?;
    if value == 0 {
        Err("From and to start at 1.".into())
    } else {
        Ok(value)
    }
}

fn take_count(cards: Vec<ListedCard>, count: &str) -> Result<Vec<ListedCard>, String> {
    let count = count.trim();
    if count.is_empty() {
        return Ok(cards);
    }
    let value: usize = count
        .parse()
        .map_err(|_| String::from("Enter a count above 0, or leave it empty."))?;
    if value == 0 {
        return Err("Enter a count above 0, or leave it empty.".into());
    }
    Ok(cards.into_iter().take(value).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(prompt: &str, grade: Option<Grade>) -> ListedCard {
        ListedCard {
            root: "lib".into(),
            deck: "deck".into(),
            prompt: prompt.into(),
            answer: "a".into(),
            grade,
        }
    }

    #[test]
    fn range_20_to_40_returns_those_21_cards() {
        let cards: Vec<ListedCard> = (1..=80)
            .map(|n| card(&format!("{n:03}"), None))
            .collect();
        let picked = select(&cards, GradePick::Any, "", "20", "40").unwrap();
        let prompts: Vec<&str> = picked.iter().map(|item| item.prompt.as_str()).collect();
        let expected: Vec<String> = (20..=40).map(|n| format!("{n:03}")).collect();
        assert_eq!(
            prompts,
            expected.iter().map(String::as_str).collect::<Vec<_>>()
        );
        assert_eq!(picked.len(), 21);
        let reversed: Vec<ListedCard> = cards.into_iter().rev().collect();
        let first = select(&reversed, GradePick::Any, "1", "", "").unwrap();
        assert_eq!(first[0].prompt, "080");
    }

    #[test]
    fn hard_filter_and_count_10_returns_ten_hard_cards() {
        let cards: Vec<ListedCard> = (1..=40)
            .map(|n| {
                let grade = if n % 2 == 0 {
                    Some(Grade::Hard)
                } else {
                    Some(Grade::Good)
                };
                card(&format!("{n:03}"), grade)
            })
            .collect();
        let picked = select(&cards, GradePick::Hard, "10", "", "").unwrap();
        assert_eq!(picked.len(), 10);
        assert!(picked.iter().all(|item| item.grade == Some(Grade::Hard)));
        assert_eq!(picked[0].prompt, "002");
        assert_eq!(picked[9].prompt, "020");
    }

    #[test]
    fn a_bad_range_does_not_return_a_queue() {
        let cards: Vec<ListedCard> = (1..=10).map(|n| card(&format!("{n:03}"), None)).collect();
        assert!(select(&cards, GradePick::Any, "", "8", "3").is_err());
        assert!(select(&cards, GradePick::Any, "", "4", "").is_err());
        assert!(select(&cards, GradePick::Any, "", "", "4").is_err());
        assert!(select(&cards, GradePick::Any, "0", "", "").is_err());
    }

    #[test]
    fn a_long_back_folds_until_more_is_opened() {
        let short = "The capital is Paris.";
        assert_eq!(fold_back(short, false), BackFold::Whole(short.into()));
        let long = "word ".repeat(80);
        let folded = fold_back(&long, false);
        let BackFold::Folded(shown) = folded else {
            panic!("expected a folded back, got {folded:?}");
        };
        assert!(shown.ends_with('…'));
        assert!(shown.chars().count() < long.chars().count());
        assert_eq!(fold_back(&long, true), BackFold::Open(long));
    }
}
