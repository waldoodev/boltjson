//! Words and numbers without quotes.

use std::borrow::Cow;

/// Words that are not text, and what JSON has for them.
const KNOWN: [(&str, &str); 25] = [
    ("true", "true"),
    ("True", "true"),
    ("TRUE", "true"),
    ("false", "false"),
    ("False", "false"),
    ("FALSE", "false"),
    ("null", "null"),
    ("Null", "null"),
    ("NULL", "null"),
    ("None", "null"),
    ("none", "null"),
    ("NONE", "null"),
    ("nil", "null"),
    ("undefined", "null"),
    ("NaN", "null"),
    ("nan", "null"),
    ("NAN", "null"),
    ("Infinity", "null"),
    ("infinity", "null"),
    ("inf", "null"),
    ("Inf", "null"),
    ("-Infinity", "null"),
    ("-infinity", "null"),
    ("-inf", "null"),
    ("+inf", "null"),
];

/// Nobody writes longer numbers than this, unless it is a computer that writes them well.
const LONGEST: usize = 512;

pub(super) fn known(word: &str) -> Option<&'static str> {
    // Most of what comes here is a number, or a word that is right already.
    match word {
        "true" => return Some("true"),
        "false" => return Some("false"),
        "null" => return Some("null"),
        _ if word.len() > 9 || word.starts_with(|c: char| c.is_ascii_digit()) => return None,
        _ => {}
    }
    KNOWN.iter().find(|(known, _)| *known == word).map(|(_, json)| *json)
}

/// The same for a word whose end is missing.
pub(super) fn cut(word: &str) -> Option<&'static str> {
    if word.is_empty() || word == "i" || word == "I" {
        return None;
    }
    KNOWN.iter().find(|(known, _)| known.starts_with(word)).map(|(_, json)| *json)
}

pub(super) fn is_plain(word: &str) -> bool {
    known(word).is_some() || any_number(word).is_some()
}

/// Writes a number in the way of JSON. Returns `None` if it is not a number, but something like
/// a date, a version or a phone number.
pub(super) fn number(word: &str) -> Option<Cow<'_, str>> {
    let number = any_number(word)?;
    // Nothing can hold numbers that are larger than all floats, unless they are whole.
    let can_be_large = number.contains(['e', 'E'])
        || number.len() > f64::MAX_10_EXP as usize && number.contains('.');
    (!can_be_large || number.parse().is_ok_and(f64::is_finite)).then_some(number)
}

/// The same, but it can also be too large.
fn any_number(word: &str) -> Option<Cow<'_, str>> {
    if !matches!(word.as_bytes().first()?, b'0'..=b'9' | b'-' | b'+' | b'.') {
        return None;
    }
    if word.bytes().all(|byte| byte.is_ascii_digit()) && (word == "0" || !word.starts_with('0')) {
        return Some(Cow::Borrowed(word));
    }
    Some(if is_json(word) { Cow::Borrowed(word) } else { Cow::Owned(fixed(word)?) })
}

fn is_json(word: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let word = word.strip_prefix('-').unwrap_or(word);
    let (number, exponent) = match word.split_once(['e', 'E']) {
        Some((number, exponent)) => (number, Some(exponent)),
        None => (word, None),
    };
    let (whole, fraction) = match number.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (number, None),
    };
    digits(whole)
        && (whole == "0" || !whole.starts_with('0'))
        && fraction.is_none_or(digits)
        && exponent.is_none_or(|e| digits(e.strip_prefix(['+', '-']).unwrap_or(e)))
}

fn fixed(word: &str) -> Option<String> {
    if word.len() > LONGEST {
        return None;
    }
    let (sign, word) = match word.strip_prefix('-') {
        Some(word) => ("-", word),
        None => ("", word.strip_prefix('+').unwrap_or(word)),
    };
    if let Some(hex) = word.strip_prefix("0x").or(word.strip_prefix("0X")) {
        let is_hex = hex.bytes().all(|byte| byte.is_ascii_hexdigit());
        let number = u64::from_str_radix(hex, 16).ok().filter(|_| is_hex)?;
        return Some(format!("{sign}{number}"));
    }
    let mut number = without_separators(word)?;
    // `1.`, `1e` and `1e+` are what is left of longer numbers.
    let is_empty = |exponent: &str| exponent.trim_start_matches(['+', '-']).is_empty();
    if let Some(at) = number.find(['e', 'E']).filter(|at| is_empty(&number[at + 1..])) {
        number.truncate(at);
    }
    if let Some(at) = number.find('.') {
        if !number[at + 1..].starts_with(|c: char| c.is_ascii_digit()) && number.len() > 1 {
            number.insert(at + 1, '0');
        }
        if at == 0 {
            number.insert(0, '0');
        }
    }
    number.insert_str(0, sign);
    is_json(&number).then_some(number)
}

/// Takes away what is between the digits of large numbers: `1_000_000` or `1,000,000`.
fn without_separators(word: &str) -> Option<String> {
    let whole = word.split(['.', 'e', 'E']).next()?;
    if whole.contains(',') {
        let mut groups = whole.split(',');
        let is_first = |group: &str| (1..=3).contains(&group.len()) && !group.starts_with('0');
        if !groups.next().is_some_and(is_first) || groups.any(|group| group.len() != 3) {
            return None;
        }
        return Some(whole.replace(',', "") + &word[whole.len()..]);
    }
    let is_digit = |byte: Option<&u8>| byte.is_some_and(u8::is_ascii_digit);
    let bytes = word.as_bytes();
    let is_between = |(at, _): (usize, &str)| {
        at > 0 && is_digit(bytes.get(at - 1)) && is_digit(bytes.get(at + 1))
    };
    word.match_indices('_').all(is_between).then(|| word.replace('_', ""))
}
