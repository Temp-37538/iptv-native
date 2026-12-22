//! Which categories are for adults, by their name alone. Meant to be right
//! when it says yes: ordinary titles, "Adult Contemporary" and Adult Swim
//! stay out of it.
use crate::text::normalize_category;

const ADULT: [&str; 7] = ["adult", "adults", "adulto", "adultos", "adulti", "adulte", "adultes"];

const STRONG: [&str; 43] = [
    "bangbros",
    "bdsm",
    "brazzer",
    "brazzers",
    "charme",
    "dorcel",
    "doroslych",
    "erotic",
    "erotica",
    "erotico",
    "eroticos",
    "erotik",
    "erotiek",
    "erotique",
    "erotyka",
    "erotika",
    "hardcore",
    "hentai",
    "hustler",
    "milf",
    "milfs",
    "nsfw",
    "onlyfans",
    "penthouse",
    "playboy",
    "porn",
    "porno",
    "pornos",
    "realitykings",
    "redlight",
    "redtube",
    "sexshop",
    "sexshops",
    "vivid",
    "vzroslye",
    "vzroslyh",
    "xhamster",
    "xvideos",
    "xvideo",
    "xnxx",
    "yetiskin",
    "youporn",
    "xxx",
];
const STRONG_PREFIXES: [&str; 6] = ["xxx", "porn", "hentai", "erot", "nsfw", "onlyfan"];
const STRONG_PHRASES: [&str; 3] = ["bang bros", "naughty america", "reality kings"];

const SEX: [&str; 7] = ["sex", "sexe", "sexes", "sexo", "sexy", "sexos", "sexys"];
/// Words that make "sex" or a lone "x" a label: "Films X", "Sex TV".
const MEDIA: [&str; 22] = [
    "4k", "canal", "canais", "canales", "channel", "channels", "cine", "cinema", "fhd", "film", "films", "hd", "live",
    "movie", "movies", "sd", "serie", "series", "tv", "uhd", "video", "videos",
];
const SAFE_PHRASES: [&str; 7] = [
    "adult album alternative",
    "adult alternative",
    "adult contemporary",
    "adult hits",
    "adult standards",
    "adult swim",
    "adult top 40",
];
const AGE_MARKS: [&str; 6] = ["18+", "21+", "+18", "+21", "fsk18", "r18"];
const AGE_PHRASES: [&str; 9] =
    ["18 plus", "plus 18", "plus18", "18plus", "21 plus", "plus 21", "plus21", "21plus", "fsk 18"];

pub fn is_adult(name: &str) -> bool {
    let name = normalize_category(name);
    if name.is_empty() {
        return false;
    }
    let words: Vec<&str> = name.split(' ').collect();
    let padded = format!(" {name} ");
    let has_phrase = |phrases: &[&str]| phrases.iter().any(|phrase| padded.contains(&format!(" {phrase} ")));
    let media = |word: &str| word == "vod" || MEDIA.contains(&word);

    let aged = words.iter().any(|word| AGE_MARKS.iter().any(|mark| word.contains(mark))) || has_phrase(&AGE_PHRASES);
    let strong =
        words.iter().any(|word| STRONG.contains(word) || STRONG_PREFIXES.iter().any(|prefix| word.starts_with(prefix)));
    let sex = words.iter().any(|word| SEX.contains(word)) && (words.len() == 1 || words.iter().any(|word| media(word)));
    // Both neighbours must be media words or absent: not "X-Men", "Formula X TV".
    let x = words.len() > 1
        && words.iter().enumerate().any(|(at, word)| {
            *word == "x" && (at == 0 || media(words[at - 1])) && words.get(at + 1).is_none_or(|next| media(next))
        });
    aged || strong
        || has_phrase(&STRONG_PHRASES)
        || sex
        || x
        || (words.iter().any(|word| ADULT.contains(word)) && !has_phrase(&SAFE_PHRASES))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_names_and_age_marks_are_adult() {
        for name in [
            "XXX",
            "Adult",
            "Adults",
            "ADULT | US",
            "VOD | XXX",
            "+18",
            "18+",
            "18 plus",
            "plus 18",
            "[18+]",
            "21+",
            "Adultos",
            "Adulte",
            "Érotique",
            "Erótico",
            "Hentai",
            "Porn",
            "Porno",
            "NSFW",
            "OnlyFans",
            "MILF",
            "Hardcore",
            "Canal Sexy",
            "Sexy Movies",
            "Sex TV",
            "Sex",
            "FSK 18",
            "R18",
            "For Adults",
            "Adults Only",
            "Adult Swim XXX",
            "Dla dorosłych",
            "Yetişkin",
            "vod18+",
            "FR | Films X",
            "Films X HD",
            "Canal X",
            "X Movies",
            "VOD X",
            "Films de sexe",
            "Sexe",
            "Films de charme",
            "Dorcel TV",
            "Playboy TV",
            "Hustler HD",
            "Penthouse",
            "Vivid",
            "Redlight HD",
            "Brazzers",
            "Bangbros",
            "Bang Bros",
            "Reality Kings",
            "Naughty America",
            "Pornhub",
            "xHamster",
            "Érotisme",
            "成人 18+",
            "XXXX",
        ] {
            assert!(is_adult(name), "{name}");
        }
    }

    #[test]
    fn ordinary_and_lookalike_names_are_not() {
        for name in [
            "X",
            "X-Men",
            "Movies X-Men",
            "VOD | X-Men Collection",
            "Formula X TV",
            "X Factor",
            "Malcolm X",
            "Charmed",
            "Sexy Beasts",
            "Adult Swim",
            "America",
            "Kings",
            "Essex",
            "Middlesex",
            "Sussex",
            "Unisex",
            "Adult Swim HD",
            "Adult Contemporary",
            "Adult Hits",
            "Sex and the City",
            "Channel 18",
            "PG-18",
            "2018 Movies",
            "Sports",
            "News",
            "Kids",
            "Documentary",
            "Premium",
            "Private",
            "Hot Hits",
            "Romance",
            "",
            "للكبار",
            "成人",
        ] {
            assert!(!is_adult(name), "{name}");
        }
    }
}
