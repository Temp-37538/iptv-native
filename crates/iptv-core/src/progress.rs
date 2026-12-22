//! Where the user stopped, and what to offer next.
use crate::model::{Kind, Series};
use serde::Serialize;
use std::collections::HashMap;

/// Past this share of its duration, a title counts as watched.
pub const COMPLETED_RATIO: f64 = 0.92;
/// Opening a title for a few seconds must not clutter "continue watching".
pub const MIN_POSITION: f64 = 10.;
const SAVE_EVERY_MS: i64 = 15_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Resume {
    /// Seconds.
    pub position: i64,
    pub duration: i64,
    pub completed: bool,
    /// Epoch milliseconds of the last save.
    pub updated_at: i64,
}

/// One entry of "continue watching": a film, or the episode a series is at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Continue {
    pub source_id: i64,
    /// `Movie` or `Series`.
    pub kind: Kind,
    /// The film or the series.
    pub id: String,
    pub name: String,
    pub image: Option<String>,
    /// For a series, the episode to play and its label ("S2 E04").
    pub episode: Option<(String, String)>,
    /// 0 for an episode not started yet.
    pub position: i64,
    pub duration: i64,
}

pub fn is_completed(position: i64, duration: i64) -> bool {
    duration > 0 && position as f64 >= duration as f64 * COMPLETED_RATIO
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NextKind {
    /// Left part way.
    Resume,
    /// The latest one is finished, this one follows it.
    Next,
    /// Nothing watched yet.
    Start,
    /// Everything after the latest one is watched too: from the beginning.
    Rewatch,
}

/// The episode to offer when a series is opened. The most recently watched
/// one decides, not the furthest.
pub fn next_episode<'a>(series: &'a Series, progress: &HashMap<String, Resume>) -> Option<(&'a str, NextKind)> {
    let order: Vec<&str> = series.episodes().map(|(_, episode)| episode.id.as_str()).collect();
    let first = *order.first()?;
    let mut latest: Option<(usize, &Resume)> = None;
    for (at, id) in order.iter().enumerate() {
        if let Some(entry) = progress.get(*id)
            && latest.is_none_or(|(_, known)| entry.updated_at > known.updated_at)
        {
            latest = Some((at, entry));
        }
    }
    let Some((at, entry)) = latest else {
        return Some((first, NextKind::Start));
    };
    if !entry.completed {
        return Some((order[at], NextKind::Resume));
    }
    let following = order[at + 1..].iter().find(|id| !progress.get(**id).is_some_and(|entry| entry.completed));
    Some(match following {
        Some(id) if progress.get(*id).is_some_and(|entry| entry.position > 0) => (id, NextKind::Resume),
        Some(id) => (id, NextKind::Next),
        None => (first, NextKind::Rewatch),
    })
}

/// `S2 E04`
pub fn episode_label(season: i64, episode: i64) -> String {
    format!("S{season} E{episode:02}")
}

/// Decides when a position is worth saving. One per playback, told the
/// position as often as the player likes.
#[derive(Debug, Default)]
pub struct Pace {
    last: Option<(i64, f64)>,
}

impl Pace {
    /// The position to save now, if any. `force` is for a pause, a seek or the
    /// window closing; `ended` for the end of the file.
    pub fn tick(&mut self, now_ms: i64, position: f64, duration: f64, force: bool, ended: bool) -> Option<f64> {
        if !duration.is_finite() || duration <= 0. || !position.is_finite() || (position < MIN_POSITION && !ended) {
            return None;
        }
        let finished = ended || position >= duration - 1.;
        if let Some((at, saved)) = self.last {
            let useless = if finished {
                // The end is always recorded, once: it marks the title watched.
                saved >= duration - 1.
            } else {
                (!force && now_ms - at < SAVE_EVERY_MS) || (position - saved).abs() < 3.
            };
            if useless {
                return None;
            }
        }
        let position = if finished { duration } else { position };
        self.last = Some((now_ms, position));
        Some(position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Episode, Season};

    fn series(ids: &[&str]) -> Series {
        let episodes = ids.iter().map(|id| Episode { id: id.to_string(), ..Default::default() }).collect();
        Series { seasons: vec![Season { number: 1, episodes, ..Default::default() }], ..Default::default() }
    }

    fn progress(entries: &[(&str, i64, bool, i64)]) -> HashMap<String, Resume> {
        let entry = |&(id, updated_at, completed, position): &(&str, i64, bool, i64)| {
            (id.to_string(), Resume { position, duration: 100, completed, updated_at })
        };
        entries.iter().map(entry).collect()
    }

    #[test]
    fn the_most_recent_episode_decides() {
        let show = series(&["a", "b", "c"]);
        for (entries, expected) in [
            (&[][..], ("a", NextKind::Start)),
            (&[("a", 1, true, 100), ("b", 2, false, 20)], ("b", NextKind::Resume)),
            (&[("a", 2, true, 100), ("b", 1, false, 0)], ("b", NextKind::Next)),
            (&[("a", 3, true, 100), ("b", 2, true, 100), ("c", 1, false, 5)], ("c", NextKind::Resume)),
            (&[("a", 1, true, 100), ("b", 2, true, 100), ("c", 3, true, 100)], ("a", NextKind::Rewatch)),
            (&[("gone", 9, false, 5)], ("a", NextKind::Start)),
        ] {
            assert_eq!(next_episode(&show, &progress(entries)), Some(expected), "{entries:?}");
        }
        assert_eq!(next_episode(&series(&[]), &HashMap::new()), None);
    }

    #[test]
    fn a_title_is_watched_near_its_end() {
        assert!(is_completed(92, 100));
        assert!(!is_completed(91, 100));
        assert!(!is_completed(50, 0));
    }

    #[test]
    fn positions_are_saved_now_and_then_and_always_at_the_end() {
        let mut pace = Pace::default();
        assert_eq!(pace.tick(0, 5., 100., false, false), None, "too early in the title");
        assert_eq!(pace.tick(0, 12., 100., false, false), Some(12.));
        assert_eq!(pace.tick(5_000, 17., 100., false, false), None, "too soon");
        assert_eq!(pace.tick(5_000, 17., 100., true, false), Some(17.), "a pause");
        assert_eq!(pace.tick(6_000, 18., 100., true, false), None, "barely moved");
        assert_eq!(pace.tick(21_000, 32., 100., false, false), Some(32.));
        assert_eq!(pace.tick(21_100, 99.5, 100., false, false), Some(100.));
        assert_eq!(pace.tick(21_200, 100., 100., true, true), None, "once");
        assert_eq!(pace.tick(90_000, 40., 100., true, false), Some(40.), "started again");
        assert_eq!(Pace::default().tick(0, 50., f64::NAN, true, false), None, "a channel has no duration");
    }
}
