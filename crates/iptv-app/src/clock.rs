//! Epoch seconds as the user's own clock shows them.
use chrono::{DateTime, Datelike, Local, Timelike};

const MONTHS: [&str; 12] = [
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];

fn local(seconds: i64) -> Option<DateTime<Local>> {
    Some(DateTime::from_timestamp(seconds, 0)?.with_timezone(&Local))
}

/// `1er janvier 2030`
pub fn date(seconds: i64) -> Option<String> {
    let at = local(seconds)?;
    let day = if at.day() == 1 { "1er".into() } else { at.day().to_string() };
    Some(format!("{day} {} {}", MONTHS[at.month0() as usize], at.year()))
}

/// `20:45`
pub fn hour(seconds: i64) -> String {
    local(seconds).map(|at| format!("{:02}:{:02}", at.hour(), at.minute())).unwrap_or_default()
}
