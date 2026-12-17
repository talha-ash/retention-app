#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grade {
    Again,
    Hard,
    Good,
    Easy,
}

pub struct Scheduled {
    pub memory: fsrs::MemoryState,
    pub due_unix: i64,
    pub log: fsrs::FSRSReview,
}

pub fn elapsed_days(opened_unix: i64, now_unix: i64) -> f32 {
    if opened_unix <= 0 || now_unix <= opened_unix {
        0.0
    } else {
        ((now_unix - opened_unix) as f64 / 86400.0) as f32
    }
}

pub fn wait_secs(
    previous: Option<&fsrs::MemoryState>,
    elapsed_days: f32,
    grade: Grade,
) -> Option<i64> {
    let Some(state) = previous else {
        return Some(match grade {
            Grade::Again => 600,
            Grade::Hard => 21_600,
            Grade::Good => 86_400,
            Grade::Easy => 345_600,
        });
    };
    let states = fsrs::FSRS::default()
        .next_states_with_elapsed_days(Some(*state), 0.90, elapsed_days)
        .ok()?;
    let interval = match grade {
        Grade::Again => states.again.interval,
        Grade::Hard => states.hard.interval,
        Grade::Good => states.good.interval,
        Grade::Easy => states.easy.interval,
    };
    Some(due_secs(interval))
}

pub fn schedule(
    previous: Option<fsrs::MemoryState>,
    elapsed_days: f32,
    grade: Grade,
    now_unix: i64,
) -> Result<Scheduled, fsrs::FSRSError> {
    let states =
        fsrs::FSRS::default().next_states_with_elapsed_days(previous, 0.90, elapsed_days)?;
    let (item, rating) = match grade {
        Grade::Again => (states.again, 1),
        Grade::Hard => (states.hard, 2),
        Grade::Good => (states.good, 3),
        Grade::Easy => (states.easy, 4),
    };
    let Some(wait) = wait_secs(previous.as_ref(), elapsed_days, grade) else {
        return Err(fsrs::FSRSError::InvalidInput);
    };
    Ok(Scheduled {
        memory: item.memory,
        due_unix: now_unix + wait,
        log: fsrs::FSRSReview {
            rating,
            delta_t: elapsed_days,
        },
    })
}

fn due_secs(interval_days: f32) -> i64 {
    (interval_days as f64 * 86400.0).round().max(1.0) as i64
}

pub fn grade_choice(selected: &[&str], correct: &[&str]) -> Grade {
    let same = selected.iter().all(|id| correct.contains(id))
        && correct.iter().all(|id| selected.contains(id));
    if same { Grade::Good } else { Grade::Again }
}

#[cfg(test)]
mod tests {
    use fsrs::FSRS;

    use super::Grade;
    use super::elapsed_days;
    use super::grade_choice;
    use super::schedule;

    #[test]
    fn first_review_is_due_after_the_fixed_delays() {
        let now_unix = 1_700_000_000;
        let cases = [
            (Grade::Again, 600),
            (Grade::Hard, 21_600),
            (Grade::Good, 86_400),
            (Grade::Easy, 345_600),
        ];
        for (grade, wait) in cases {
            let scheduled = schedule(None, 0.0, grade, now_unix).expect("schedule");
            assert_eq!(scheduled.due_unix, now_unix + wait);
            assert_eq!(scheduled.log.delta_t, 0.0);
        }
    }

    #[test]
    fn first_review_stores_the_fsrs_memory_state() {
        let now_unix = 1_700_000_000;
        let states = FSRS::default()
            .next_states_with_elapsed_days(None, 0.90, 0.0)
            .expect("next_states");
        let cases = [
            (Grade::Again, &states.again, 1),
            (Grade::Hard, &states.hard, 2),
            (Grade::Good, &states.good, 3),
            (Grade::Easy, &states.easy, 4),
        ];
        for (grade, item, rating) in cases {
            let scheduled = schedule(None, 0.0, grade, now_unix).expect("schedule");
            assert_eq!(scheduled.memory, item.memory);
            assert_eq!(scheduled.log.rating, rating);
        }
    }

    #[test]
    fn later_review_due_follows_elapsed_days() {
        let now_unix = 1_700_000_000;
        let seed = schedule(None, 0.0, Grade::Good, now_unix)
            .expect("schedule")
            .memory;
        let rested = schedule(Some(seed), 1.0, Grade::Good, now_unix).expect("schedule");
        let fresh = schedule(Some(seed), 0.0, Grade::Good, now_unix).expect("schedule");
        let states = FSRS::default()
            .next_states_with_elapsed_days(Some(seed), 0.90, 1.0)
            .expect("next_states");
        let due = now_unix + (states.good.interval as f64 * 86400.0).round().max(1.0) as i64;
        assert_eq!(rested.due_unix, due);
        assert_eq!(rested.memory, states.good.memory);
        assert_eq!(rested.log.delta_t, 1.0);
        assert_ne!(rested.due_unix, fresh.due_unix);
    }

    #[test]
    fn elapsed_days_is_zero_until_time_has_passed() {
        let now_unix = 1_700_000_000;
        assert_eq!(elapsed_days(0, now_unix), 0.0);
        assert_eq!(elapsed_days(-5, now_unix), 0.0);
        assert_eq!(elapsed_days(now_unix, now_unix), 0.0);
        assert_eq!(elapsed_days(now_unix, now_unix - 1), 0.0);
        assert_eq!(elapsed_days(now_unix - 86_400, now_unix), 1.0);
    }

    #[test]
    fn grade_choice_same_ids_returns_good() {
        assert_eq!(
            grade_choice(&["good", "again"], &["again", "good"]),
            Grade::Good
        );
    }

    #[test]
    fn grade_choice_missing_id_returns_again() {
        assert_eq!(grade_choice(&["again"], &["again", "good"]), Grade::Again);
    }

    #[test]
    fn grade_choice_extra_id_returns_again() {
        assert_eq!(
            grade_choice(&["again", "good", "easy"], &["again", "good"]),
            Grade::Again
        );
    }
}
