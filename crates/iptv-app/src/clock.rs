//! Epoch seconds as the user's own clock shows them.
use chrono::{DateTime, Datelike, Local, Timelike};

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn local(seconds: i64) -> Option<DateTime<Local>> {
    Some(DateTime::from_timestamp(seconds, 0)?.with_timezone(&Local))
}

/// `Jan 1, 2030`
pub fn date(seconds: i64) -> Option<String> {
    let at = local(seconds)?;
    Some(format!("{} {}, {}", MONTHS[at.month0() as usize], at.day(), at.year()))
}

/// `20:45`
pub fn hour(seconds: i64) -> String {
    local(seconds).map(|at| format!("{:02}:{:02}", at.hour(), at.minute())).unwrap_or_default()
}
