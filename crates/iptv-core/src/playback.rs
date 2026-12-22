//! What the player needs to decide, whatever window it lives in.
use crate::model::Account;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// mpv's `volume` applies the cube of the percentage: 50 plays at 12.5 % of
/// the amplitude. The slider is linear in amplitude, so it is converted.
pub fn mpv_volume(slider: f64) -> f64 {
    (slider.clamp(0., 100.) / 100.).cbrt() * 100.
}

/// A channel that drops usually comes back: how long to wait before the
/// automatic retry number `attempt` (from 0), or `None` to give up.
pub fn live_retry(attempt: usize) -> Option<Duration> {
    [2, 4, 8].get(attempt).map(|seconds| Duration::from_secs(*seconds))
}

/// Playing this long means the channel is back: the retries start over.
pub const LIVE_RETRY_RESET: Duration = Duration::from_secs(10);

/// The channels before and after the current one, wrapping around like a
/// remote. `None` when it is alone or not in the list.
pub fn neighbors<T>(channels: &[T], is_current: impl Fn(&T) -> bool) -> Option<(&T, &T)> {
    let at = channels.iter().position(is_current)?;
    let count = channels.len();
    (count > 1).then(|| (&channels[(at + count - 1) % count], &channels[(at + 1) % count]))
}

/// The subtitles last chosen. Kept as `None` for "off".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleChoice {
    /// As `language` gives it.
    pub language: String,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleTrack {
    pub id: i64,
    pub language: Option<String>,
    pub title: Option<String>,
}

/// One code per language: files use two letters, or either of the two
/// three-letter codes some languages have.
pub fn language(code: &str) -> String {
    let code = code.trim().to_ascii_lowercase();
    let base = code.split(['-', '_']).next().unwrap_or_default();
    match base {
        "en" => "eng",
        "fr" | "fre" => "fra",
        "es" => "spa",
        "de" | "ger" => "deu",
        "it" => "ita",
        "pt" => "por",
        "nl" | "dut" => "nld",
        "ar" => "ara",
        "tr" => "tur",
        "ru" => "rus",
        "pl" => "pol",
        "ja" => "jpn",
        "ko" => "kor",
        "zh" | "chi" => "zho",
        "hi" => "hin",
        "sv" => "swe",
        "da" => "dan",
        "no" => "nor",
        "fi" => "fin",
        "el" | "gre" => "ell",
        "he" => "heb",
        "cs" | "cze" => "ces",
        "ro" | "rum" => "ron",
        "hu" => "hun",
        "uk" => "ukr",
        "fa" | "per" => "fas",
        other => other,
    }
    .to_owned()
}

/// What to remember of a chosen track. One without a language is not kept.
pub fn remember_subtitle(track: Option<&SubtitleTrack>) -> Option<SubtitleChoice> {
    let track = track?;
    let language = language(track.language.as_deref()?);
    (!language.is_empty()).then(|| SubtitleChoice { language, title: track.title.clone() })
}

/// The track for a new title: the same language as last time, and the same
/// name when there are several.
pub fn choose_subtitle(tracks: &[SubtitleTrack], choice: Option<&SubtitleChoice>) -> Option<i64> {
    let choice = choice?;
    let title = |title: Option<&str>| title.unwrap_or_default().trim().to_lowercase();
    let wanted = title(choice.title.as_deref());
    let mut same =
        tracks.iter().filter(|track| track.language.as_deref().is_some_and(|l| language(l) == choice.language));
    let first = same.clone().next()?;
    Some(same.find(|track| title(track.title.as_deref()) == wanted).unwrap_or(first).id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Subscription {
    Active,
    /// Ends in this many days or fewer than eight: 0 is today.
    EndsIn(i64),
    Expired,
    /// Banned, disabled or suspended by the provider.
    Blocked,
}

pub fn subscription(account: &Account, now: i64) -> Subscription {
    let status = account.status.to_lowercase();
    if matches!(status.as_str(), "banned" | "disabled" | "inactive" | "suspended") {
        return Subscription::Blocked;
    }
    if status == "expired" || account.expires_at.is_some_and(|at| at <= now) {
        return Subscription::Expired;
    }
    match account.expires_at.map(|at| at.div_euclid(86_400) - now.div_euclid(86_400)) {
        Some(days) if days <= 7 => Subscription::EndsIn(days),
        _ => Subscription::Active,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_volume_slider_is_linear_in_amplitude() {
        assert_eq!(mpv_volume(0.), 0.);
        assert_eq!(mpv_volume(150.), 100.);
        assert!((mpv_volume(12.5) - 50.).abs() < 1e-9);
    }

    #[test]
    fn channels_wrap_around() {
        let list = ["a", "b", "c"];
        assert_eq!(neighbors(&list, |id| *id == "b"), Some((&"a", &"c")));
        assert_eq!(neighbors(&list, |id| *id == "a"), Some((&"c", &"b")));
        assert_eq!(neighbors(&list, |id| *id == "z"), None);
        assert_eq!(neighbors(&["a"], |id| *id == "a"), None);
    }

    #[test]
    fn subtitles_follow_the_language_then_the_title() {
        let track = |id, language: &str, title: &str| SubtitleTrack {
            id,
            language: Some(language.into()),
            title: Some(title.into()),
        };
        let tracks = [track(1, "eng", "Full"), track(2, "fre", "Forced"), track(3, "fr-FR", "Full")];
        let choice = |language: &str, title: Option<&str>| {
            Some(SubtitleChoice { language: language.into(), title: title.map(Into::into) })
        };
        assert_eq!(choose_subtitle(&tracks, None), None);
        assert_eq!(choose_subtitle(&tracks, choice("fra", Some(" full")).as_ref()), Some(3));
        assert_eq!(choose_subtitle(&tracks, choice("fra", Some("SDH")).as_ref()), Some(2));
        assert_eq!(choose_subtitle(&tracks, choice("spa", None).as_ref()), None);
        assert_eq!(remember_subtitle(Some(&tracks[1])), choice("fra", Some("Forced")));
        assert_eq!(remember_subtitle(Some(&SubtitleTrack { id: 4, language: None, title: None })), None);
    }

    #[test]
    fn subscriptions_warn_during_their_last_week() {
        const DAY: i64 = 86_400;
        let now = 20_767 * DAY + DAY / 2;
        let state = |status: &str, expires_at| {
            let account =
                Account { status: status.into(), expires_at, active_connections: None, max_connections: None };
            subscription(&account, now)
        };
        assert_eq!(state("Active", None), Subscription::Active);
        assert_eq!(state("Active", Some(now + 8 * DAY)), Subscription::Active);
        assert_eq!(state("Active", Some(now + 7 * DAY)), Subscription::EndsIn(7));
        assert_eq!(state("Active", Some(now + 60)), Subscription::EndsIn(0));
        assert_eq!(state("Active", Some(now)), Subscription::Expired);
        assert_eq!(state("Expired", None), Subscription::Expired);
        assert_eq!(state("Banned", Some(now + 90 * DAY)), Subscription::Blocked);
    }
}
