#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeckReport {
    pub root: String,
    pub name: String,
    pub on: bool,
    pub start_min: i64,
    pub end_min: i64,
    pub gap_min: i64,
    pub next_in: Option<i64>,
    pub new_today: u32,
    pub cards: u32,
    pub unseen: u32,
    pub again: u32,
    pub hard: u32,
    pub good: u32,
    pub easy: u32,
}

#[derive(Debug)]
pub struct View {
    pub query: String,
    pub selected: Option<(String, String)>,
}

impl View {
    pub fn new() -> Self {
        Self {
            query: String::new(),
            selected: None,
        }
    }

    pub fn set_query(&mut self, query: String) {
        self.query = query;
    }

    pub fn select(&mut self, root: String, name: String) {
        self.selected = Some((root, name));
    }

    pub fn back(&mut self) {
        self.selected = None;
    }
}

pub fn listed<'a>(reports: &'a [DeckReport], query: &str) -> Vec<&'a DeckReport> {
    let mut rows: Vec<&DeckReport> = reports.iter().collect();
    rows.sort_by(|left, right| {
        left.next_in
            .is_none()
            .cmp(&right.next_in.is_none())
            .then(left.next_in.cmp(&right.next_in))
            .then(left.root.cmp(&right.root))
            .then(left.name.cmp(&right.name))
    });
    let query = query.trim();
    if query.is_empty() {
        rows.truncate(4);
        return rows;
    }
    let needle = query.to_lowercase();
    rows.into_iter()
        .filter(|deck| deck.name.to_lowercase().contains(&needle))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(name: &str, on: bool, next_in: Option<i64>) -> DeckReport {
        DeckReport {
            root: "desk".into(),
            name: name.into(),
            on,
            start_min: 540,
            end_min: 1080,
            gap_min: 45,
            next_in,
            new_today: 0,
            cards: 0,
            unseen: 0,
            again: 0,
            hard: 0,
            good: 0,
            easy: 0,
        }
    }

    fn names<'a>(rows: &[&'a DeckReport]) -> Vec<&'a str> {
        rows.iter().map(|row| row.name.as_str()).collect()
    }

    #[test]
    fn empty_query_keeps_the_four_soonest() {
        let decks = vec![
            report("Fifty", true, Some(50)),
            report("Ten", true, Some(10)),
            report("Forty", true, Some(40)),
            report("Twenty", true, Some(20)),
            report("Thirty", true, Some(30)),
        ];
        assert_eq!(
            names(&listed(&decks, "")),
            vec!["Ten", "Twenty", "Thirty", "Forty"]
        );
    }

    #[test]
    fn a_query_returns_the_deck_the_default_list_hid() {
        let decks = vec![
            report("Fifty", true, Some(50)),
            report("Ten", true, Some(10)),
            report("Forty", true, Some(40)),
            report("Twenty", true, Some(20)),
            report("Thirty", true, Some(30)),
        ];
        assert_eq!(names(&listed(&decks, "  fifty ")), vec!["Fifty"]);
    }

    #[test]
    fn an_off_deck_stays_out_of_the_default_four_until_named() {
        let decks = vec![
            report("Ten", true, Some(10)),
            report("Twenty", true, Some(20)),
            report("Thirty", true, Some(30)),
            report("Forty", true, Some(40)),
            report("Shelf", false, None),
        ];
        assert_eq!(
            names(&listed(&decks, "")),
            vec!["Ten", "Twenty", "Thirty", "Forty"]
        );
        assert_eq!(names(&listed(&decks, "shelf")), vec!["Shelf"]);
    }
}
