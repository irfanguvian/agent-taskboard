use rusqlite::params;

use crate::App;
use crate::core::Outcome;

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const STEPS: [i64; 6] = [0, 1, 2, 3, 4, 6];
const MONDAY_SHIFT: i64 = 3;
const AWAKE_SECS: i64 = 60;
const LONGEST_LOOK_GAP: i64 = 20;
const LAST_START_GRACE: i64 = MINUTE;

pub(crate) const WHY_NO_PLAN: &str = "choose at least one day, every 1, 2, 3, 4 or 6 hours or once a day, and an end that is later than the start";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Plan {
    pub(crate) every_hours: i64,
    pub(crate) from: i64,
    pub(crate) until: i64,
    pub(crate) days: [bool; 7],
}

#[derive(Clone, Copy)]
pub(crate) struct Marks {
    pub(crate) latest: Option<i64>,
    pub(crate) saved_at: Option<i64>,
}

impl Marks {
    fn shifted(self, offset: i64) -> Marks {
        Marks {
            latest: self.latest.map(|at| at + offset),
            saved_at: self.saved_at.map(|at| at + offset),
        }
    }
}

pub(crate) fn minutes_of(clock: &str) -> Option<i64> {
    let (hours, minutes) = clock.split_once(':')?;
    let number = |text: &str| -> Option<i64> {
        (text.len() == 2 && text.bytes().all(|letter| letter.is_ascii_digit()))
            .then(|| text.parse().ok())
            .flatten()
    };
    let (hours, minutes) = (number(hours)?, number(minutes)?);
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

pub(crate) fn clock_text(minutes: i64) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

pub(crate) fn days_text(days: &[bool; 7]) -> String {
    days.iter()
        .map(|day| if *day { '1' } else { '0' })
        .collect()
}

pub(crate) fn read_days(text: &str) -> [bool; 7] {
    let mut days = [false; 7];
    for (day, letter) in days.iter_mut().zip(text.chars()) {
        *day = letter == '1';
    }
    days
}

impl Plan {
    pub(crate) fn can_run(&self) -> bool {
        STEPS.contains(&self.every_hours)
            && self.days.contains(&true)
            && (self.every_hours == 0 || self.from < self.until)
    }

    fn is_chosen(&self, day: i64) -> bool {
        self.days[(day + MONDAY_SHIFT).rem_euclid(7) as usize]
    }

    fn end_of(&self, day: i64) -> i64 {
        let end = if self.every_hours == 0 {
            24 * 60 - 1
        } else {
            self.until
        };
        day * DAY + end * MINUTE
    }

    fn due_on(&self, day: i64, marks: Marks) -> Option<i64> {
        if !self.is_chosen(day) {
            return None;
        }
        let is_on_day = |at: &i64| at.div_euclid(DAY) == day;
        let latest = marks.latest.filter(is_on_day);
        let saved_at = marks.saved_at.filter(is_on_day);
        let is_after_save = |at: &i64| saved_at.is_none_or(|saved_at| *at > saved_at);
        let first = day * DAY + self.from * MINUTE;
        if self.every_hours == 0 {
            return Some(first).filter(|first| latest.is_none() && is_after_save(first));
        }
        let (step, end) = (self.every_hours * HOUR, self.end_of(day));
        let mut next = match latest {
            Some(latest) if latest >= first => latest + step,
            _ => first,
        };
        while !is_after_save(&next) {
            next += step;
        }
        if next <= end {
            return Some(next);
        }
        Some(end).filter(|end| next - end <= step / 6 && is_after_save(end))
    }

    fn due_today(&self, marks: Marks, now: i64) -> Option<i64> {
        let today = now.div_euclid(DAY);
        self.due_on(today, marks)
            .filter(|_| now < self.end_of(today) + LAST_START_GRACE)
    }

    pub(crate) fn next_run_at(&self, marks: Marks, now: i64, offset: i64) -> Option<i64> {
        let (marks, now) = (marks.shifted(offset), now + offset);
        let today = now.div_euclid(DAY);
        self.due_today(marks, now)
            .map(|due| due.max(now))
            .or_else(|| (today + 1..=today + 7).find_map(|day| self.due_on(day, marks)))
            .map(|due| due - offset)
    }

    pub(crate) fn is_due(&self, marks: Marks, now: i64, offset: i64) -> bool {
        self.due_today(marks.shifted(offset), now + offset)
            .is_some_and(|due| due <= now + offset)
    }
}

#[derive(Default)]
pub(crate) struct AwakeWatch {
    since: Option<i64>,
    looked_at: Option<i64>,
}

impl App {
    fn is_awake_for_a_minute(&self) -> bool {
        let now = self.now();
        let is_awake = self.inner.config.wake.is_fully_awake();
        let Ok(mut watch) = self.inner.awake_watch.lock() else {
            return false;
        };
        let has_hole = watch
            .looked_at
            .is_none_or(|looked_at| !(0..=LONGEST_LOOK_GAP).contains(&(now - looked_at)));
        watch.looked_at = Some(now);
        watch.since = match watch.since {
            _ if !is_awake => None,
            Some(since) if !has_hole => Some(since),
            _ => Some(now),
        };
        watch.since.is_some_and(|since| now - since >= AWAKE_SECS)
    }

    fn first_due_button(&self) -> Outcome<Option<i64>> {
        let (now, offset) = (self.now(), self.inner.deps.clock.local_offset());
        self.with_db(|connection| {
            Ok(crate::buttons::repeating_buttons(connection)?
                .into_iter()
                .find(|button| button.is_due(now, offset))
                .map(|button| button.id))
        })
    }

    pub(crate) async fn start_due_button(&self, free: u8) {
        if !self.is_awake_for_a_minute() {
            return;
        }
        let Ok(Some(id)) = self.first_due_button() else {
            return;
        };
        let has_room = self.with_db(|connection| {
            Ok(i64::from(free) >= self.queue_load(connection)?.needs_percent)
        });
        if !matches!(has_room, Ok(true)) {
            return;
        }
        if let Err(fail) = self.start_button(id, true).await {
            eprintln!("tb: button {id} did not start by itself: {fail:?}");
            let now = self.now();
            let _ = self.with_db(|connection| {
                connection.execute(
                    "UPDATE buttons SET last_run_at = ?1 WHERE id = ?2",
                    params![now, id],
                )?;
                Ok(())
            });
        }
    }
}
