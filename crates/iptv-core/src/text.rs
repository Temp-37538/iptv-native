//! Names folded for comparison: no accents, no case, no punctuation.
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// Letters Unicode does not decompose into a base letter and an accent.
fn plain_letters(letter: char) -> Option<&'static str> {
    Some(match letter {
        'æ' => "ae",
        'ð' | 'đ' => "d",
        'ı' => "i",
        'ł' => "l",
        'ø' => "o",
        'œ' => "oe",
        'ß' => "ss",
        'þ' => "th",
        _ => return None,
    })
}

/// Folds `value` and turns every run of characters not in `keep` into one space.
fn fold(value: &str, keep: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(value.len());
    let mut gap = false;
    let mut push = |letter: char| {
        if !keep(letter) {
            gap = true;
            return;
        }
        if gap && !out.is_empty() {
            out.push(' ');
        }
        gap = false;
        out.push(letter);
    };
    for letter in value.nfd().filter(|letter| !is_combining_mark(*letter)).flat_map(char::to_lowercase) {
        // Lowercasing can itself produce a mark ("İ").
        if is_combining_mark(letter) {
            continue;
        }
        match plain_letters(letter) {
            Some(letters) => letters.chars().for_each(&mut push),
            None => push(letter),
        }
    }
    out
}

/// For searching: every script's letters and digits are kept.
pub fn normalize_search(value: &str) -> String {
    fold(value, char::is_alphanumeric)
}

/// For classifying category names: Latin letters, digits and "+" only.
pub fn normalize_category(value: &str) -> String {
    let value = value.replace('＋', "+");
    fold(&value, |letter| letter.is_ascii_alphanumeric() || letter == '+')
}

pub const QUERY_MIN: usize = 2;
pub const QUERY_MAX: usize = 64;
pub const MAX_TOKENS: usize = 6;

/// The words to look for, or `None` when the query is too short or too long.
pub fn search_tokens(query: &str) -> Option<Vec<String>> {
    let query = query.trim();
    if query.chars().count() > QUERY_MAX {
        return None;
    }
    let normalized = normalize_search(query);
    if normalized.chars().count() < QUERY_MIN {
        return None;
    }
    let mut tokens: Vec<String> = Vec::new();
    for token in normalized.split(' ') {
        if !tokens.iter().any(|known| known == token) {
            tokens.push(token.to_owned());
        }
    }
    tokens.truncate(MAX_TOKENS);
    Some(tokens)
}

pub(crate) fn clip(value: &str, max: usize) -> String {
    value.trim().chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latin_text_is_folded_and_other_scripts_are_kept() {
        for (given, expected) in [
            ("Amélie", "amelie"),
            ("Spider-Man: No Way Home", "spider man no way home"),
            ("Ø Œuvre", "o oeuvre"),
            ("Straße", "strasse"),
            ("فيلم عربي", "فيلم عربي"),
            ("Матрица", "матрица"),
            ("蜘蛛侠", "蜘蛛侠"),
            ("İstanbul", "istanbul"),
            ("", ""),
            ("!? - _", ""),
        ] {
            assert_eq!(normalize_search(given), expected, "{given}");
        }
    }

    #[test]
    fn search_tokens_are_bounded_and_unique() {
        let tokens = |query: &str| search_tokens(query);
        assert_eq!(tokens("a"), None);
        assert_eq!(tokens("!?"), None);
        assert_eq!(tokens(&"x".repeat(QUERY_MAX + 1)), None);
        assert_eq!(tokens("  Spider   Man spider  ").unwrap(), ["spider", "man"]);
        assert_eq!(
            tokens("one two three four five six seven").unwrap(),
            ["one", "two", "three", "four", "five", "six"]
        );
    }

    #[test]
    fn category_names_keep_latin_letters_and_plus() {
        assert_eq!(normalize_category("VOD | [18+]"), "vod 18+");
        assert_eq!(normalize_category("18＋"), "18+");
        assert_eq!(normalize_category("成人"), "");
        assert_eq!(normalize_category("Dla dorosłych"), "dla doroslych");
    }
}
