//! Finding the JSON in a longer text.

use super::build::Start;
use super::escapes::{About, unescaped, without_entities};
use super::look::{Effort, Kind, Text};
use super::out::Out;
use super::words;

/// Where a document is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    pub at: usize,
    pub start: Start,
    /// It does not go on after this.
    pub limit: usize,
    /// It does not matter what comes after the document.
    pub is_sure: bool,
}

/// Some models write what they think before the answer, and there can be JSON in it.
pub(super) fn after_thinking(text: &Text<'_>) -> usize {
    let all = text.all;
    if all.trim_start().starts_with(['{', '[']) {
        return 0;
    }
    let has_start = end_of_thoughts(all).is_some();
    // Where the thoughts end, and up to where everything is clear.
    let (mut last, mut done) = (0, 0);
    for (at, _) in all.match_indices("</") {
        let ends = ["</think>", "</thinking>", "</reasoning>"];
        let Some(tag) = ends.into_iter().find(|tag| all[at..].starts_with(tag)) else { continue };
        if at < done {
            continue;
        }
        // The first one always counts if the text starts with thoughts.
        let is_clear = has_start && last == 0;
        match if is_clear { None } else { end_of_holder(text, done, at) } {
            Some(end) => done = end,
            None => (last, done) = (at + tag.len(), at + tag.len()),
        }
    }
    // If there is nothing after it, it is better to take what there is.
    let has_more = all[last..].contains(['{', '[']);
    if has_more { last } else { 0 }
}

/// Where the document ends that has this place in one of its strings, if there is one.
fn end_of_holder(text: &Text<'_>, from: usize, inside: usize) -> Option<usize> {
    let mut at = from;
    while let Some(len) = text.part(at, inside).find(['{', '[']) {
        at += len;
        match text.end_of(at, false) {
            Some(end) if end <= inside => at = end,
            Some(end) if text.is_in_string(at, inside) => return Some(end),
            // The rest of it could still be missing.
            None if is_member(text, text.skip(at + 1)) && text.is_in_string(at, inside) => {
                return Some(text.all.len());
            }
            _ => at += 1,
        }
    }
    None
}

/// The tag after the thoughts, if a text starts with some.
pub fn end_of_thoughts(all: &str) -> Option<&'static str> {
    let tags =
        [("<think>", "</think>"), ("<thinking>", "</thinking>"), ("<reasoning>", "</reasoning>")];
    let (_, end) = tags.into_iter().find(|(start, _)| all.trim_start().starts_with(start))?;
    Some(end)
}

/// How sure it is that something is what the text is about.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// Some words in brackets, but at the start of the text.
    Words,
    /// This could be a number of a source, or an empty list that is only mentioned.
    Mention,
    /// The members of an object, but there is no bracket, or there are no quotes.
    Members,
    /// JSON in the middle of a line. It could be an example before the real thing.
    Inline,
    Block,
}

/// Finds the next document in a text.
///
/// If there is one already, then others only count if they are right after it, in a block of
/// their own, or at the start of a line.
pub(super) fn find_document(text: &Text<'_>, from: usize, is_next: bool) -> Option<Place> {
    let place = |at, start| Place { at, start, limit: text.all.len(), is_sure: false };
    let first = first_after(text, from, is_next);
    // The first good place, as long as there could be a better one.
    let mut best: Option<(Rank, Place)> = None;
    let mut keep = |rank: Rank, place: Place| {
        if !is_next && best.is_none_or(|(other, _)| other < rank) {
            best = Some((rank, place));
        }
    };
    let mut at = first;
    loop {
        let rest = text.all.as_bytes().get(at..).unwrap_or_default();
        let is_special = |byte: &u8| matches!(byte, b'{' | b'[' | b'(' | b'`' | b'"' | 0xE2 | 0xEF);
        match rest.iter().position(is_special) {
            Some(len) => at += len,
            None => break,
        }
        let is_start = at == first || text.column(at).is_some();
        if text.is_fence(at) {
            let (name, inside) = text.fence(at);
            if let Some(start) = start_of_block(text, inside, name) {
                let limit = text.end_of_block(inside);
                let found = Place { at: inside, start, limit, is_sure: false };
                if is_start || name == "json" {
                    return Some(Place { is_sure: true, ..found });
                }
                keep(Rank::Block, found);
            }
            at = inside.max(at + 3);
            continue;
        }
        if let Some((kind, len)) = text.opener(at) {
            let next = text.skip(at + len);
            let is_plain = text.plain(next).is_some_and(|end| text.is_alone(end));
            let is_strong = match kind {
                Kind::Object => is_member(text, next) || text.is_name_without_colon(next),
                Kind::Array => text.value(next) && !is_plain || is_start && is_list(text, next),
                Kind::Round => false,
            };
            if kind == Kind::Round && !is_start {
                // `callback({"a": 1})`
                at += len;
                continue;
            }
            // `{name: Ann, "age": 5}`. If there are no quotes at all, this could be code.
            let is_weak = kind == Kind::Object && !is_strong;
            let second = if is_weak { text.second_name(next) } else { None };
            let second = second.filter(|name| name.is_quoted || is_start);
            // `Here it is: {"a": 1}` can be only an example before the real one, but not if it has
            // more lines.
            let is_first = is_strong && is_start;
            let end = if is_first { None } else { text.end_of(at, second.is_none()) };
            if is_first || is_strong && !is_next && end.is_none() {
                return Some(Place { is_sure: true, ..place(at, Start::Bracket) });
            }
            let has_value = text.holds_values(at + len) || text.stops(next);
            if is_next && at == first && has_value {
                return Some(place(at, Start::Bracket));
            }
            let rank = match (kind, second) {
                _ if is_strong => Some(Rank::Inline),
                (_, Some(name)) if name.is_quoted => Some(Rank::Inline),
                (_, Some(_)) => Some(Rank::Members),
                _ if has_value => Some(Rank::Mention),
                (Kind::Object | Kind::Array, _) if at == first => Some(Rank::Words),
                _ => None,
            };
            if let Some(rank) = rank {
                keep(rank, place(at, Start::Bracket));
            }
            if second.is_some() && end.is_none() {
                // Everything after this is a part of it.
                break;
            }
            at = end.unwrap_or(at + len);
            continue;
        }
        if is_start && text.quote(at).is_some() && is_member(text, at) {
            // `"a": 1}`
            keep(Rank::Members, place(at, Start::Member));
        }
        at += text.width(at);
    }
    if best.is_none() && !is_next {
        // `callback(5);`
        let bracket = text.call(first);
        if let Some(end) = bracket.and_then(|at| text.end_in_line(at)) {
            let is_all = text.is_end(text.skip(end + text.comma(end)));
            return is_all.then(|| place(first, Start::Bracket));
        }
        return has_items(text, first).then(|| place(first, Start::Item));
    }
    best.map(|(_, place)| place)
}

/// Are there several values here, but no brackets around them? There must be nothing else.
fn has_items(text: &Text<'_>, first: usize) -> bool {
    let mut at = first;
    let mut count = 0;
    loop {
        let quote = text.quote(at);
        let end = match quote {
            Some((quote, len)) => text.next_quote(at + len, quote).map(|end| end + text.width(end)),
            None => text.plain(at),
        };
        // The text can end in the middle of the last one.
        let Some(end) = end else { return count > 0 && quote.is_some() };
        count += 1;
        let next = text.skip_after(end);
        let comma = text.comma(next);
        if let Some((Kind::Array, len)) = text.closer(next) {
            return text.is_end(text.skip(next + len));
        }
        at = text.skip(next + comma);
        if text.is_end(at) {
            return count > 1;
        }
        if comma == 0 && !text.breaks(end, next) {
            return false;
        }
    }
}

/// Where the text goes on after the last document, or after space at its start.
fn first_after(text: &Text<'_>, from: usize, is_next: bool) -> usize {
    let mut at = text.skip_all(from, false);
    loop {
        let len = match text.closer(at) {
            _ if !is_next => 0,
            Some((_, len)) => len,
            None => text.comma(at),
        };
        if len == 0 {
            return at;
        }
        at = text.skip_all(at + len, false);
    }
}

/// Is there a member of an object here? Without quotes around its name, there has to be
/// something behind it that cannot be anything else but a value.
fn is_member(text: &Text<'_>, at: usize) -> bool {
    let value = |colon: usize| text.value(text.skip(colon + text.colon(colon)));
    let is_member = text.name(at).is_some_and(|name| name.is_quoted || value(name.colon));
    // `{{"a": 1}}`
    is_member || text.is_nested(at) && text.get(at) == b'{'
}

/// Is there an item here, and a comma after it?
fn is_list(text: &Text<'_>, at: usize) -> bool {
    text.plain(at).is_some_and(|end| text.comma(text.skip(end)) != 0)
}

/// Finds out if there is JSON in a block of code.
fn start_of_block(text: &Text<'_>, at: usize, name: &str) -> Option<Start> {
    let Some((_, len)) = text.opener(at) else {
        let is_start = text.quote(at).is_some() && is_member(text, at);
        return is_start.then_some(Start::Member);
    };
    let next = text.skip(at + len);
    let is_json = name.to_ascii_lowercase().starts_with("json");
    let is_start = is_json
        || text.value(next)
        || text.closer(next).is_some()
        || is_member(text, next)
        || text.second_name(next).is_some_and(|name| name.is_quoted);
    is_start.then_some(Start::Bracket)
}

/// There is no list and no object in the text. If it is nothing but one value, that is fine as
/// well, and so are values that have a block of code for themselves. Returns how many there are.
///
/// Returns how many there are, and if the text ended before the last one did.
pub(super) fn single_values(text: &Text<'_>, out: &mut Out) -> (usize, bool) {
    let mut content = text.all.trim().trim_end_matches(',').trim_end();
    if let Some(rest) = content.strip_prefix("```") {
        let rest = rest.trim_end_matches('`').trim();
        // The first word can be the name of the language.
        content = match rest.split_once(char::is_whitespace) {
            Some((name, rest)) if name.bytes().all(|c| c.is_ascii_alphanumeric()) => rest.trim(),
            _ => rest,
        };
    }
    if let Some(is_cut_off) = single_value(content, "", out) {
        return (1, is_cut_off);
    }
    let (mut count, mut at, mut is_cut_off) = (0, 0, false);
    while let Some(fence) = text.find(at, "```") {
        let (name, inside) = text.fence(fence);
        let end = text.end_of_block(inside);
        let is_json = name.is_empty() || name.to_ascii_lowercase().starts_with("json");
        if is_json && text.column(fence).is_some() {
            let before = if count > 0 { ", " } else { "" };
            if let Some(is_cut) = single_value(text.part(inside, end).trim(), before, out) {
                count += 1;
                is_cut_off |= is_cut;
            }
        }
        at = end.max(inside) + 3;
    }
    (count, is_cut_off)
}

/// Adds the only value that is in a text, with something before it. There is nothing if it is
/// something else. Returns if its end is missing.
fn single_value(content: &str, before: &str, out: &mut Out) -> Option<bool> {
    if let Some(word) = words::known(content) {
        out.add(before);
        out.add(word);
        return Some(false);
    }
    if let Some(number) = words::number(content) {
        out.add(before);
        out.add(&number);
        return Some(false);
    }
    let effort = Effort::new(content);
    let text = Text::new(content, &effort);
    let (quote, len) = text.quote(0)?;
    let last = content.char_indices().next_back().map_or(0, |(at, _)| at);
    let is_end = text.quote(last).is_some_and(|(other, _)| quote.ends_with(other));
    let end = match last >= len && is_end {
        true => last,
        // The last quote is missing, but this is only sure if there are no others.
        false if text.next_quote(len, quote).is_none() => content.len(),
        false => return None,
    };
    out.add(before);
    out.add("\"");
    let is_cut = end == content.len();
    let about = About { is_cut, quote: quote.byte(), ..About::default() };
    out.contents(text.part(len, end), about);
    out.add("\"");
    Some(is_cut)
}

/// If all quotes of a document have a backslash, or are written in the way of web pages, then
/// this takes it away.
pub(super) fn without_disguise(all: &str) -> Option<String> {
    // Whatever comes after the first quote of the document does not matter any more.
    let bracket = all.find(['{', '[']).unwrap_or(0);
    let start = all[bracket..].find('"').map_or(all, |len| &all[..=bracket + len]);
    let is_first = |mark: &str| {
        let Some(at) = start.find(mark) else { return false };
        let before = start[..at].trim_end_matches('\\').trim_end();
        let before = before.trim_end_matches("\\n").trim_end();
        before.is_empty() || before.ends_with(['{', '['])
    };
    if start.ends_with("\\\"") && is_first("\\\"") {
        return unescaped(all);
    }
    let entities = ["&quot;", "&#34;", "&#x22;"];
    let has_entity = start.contains('&') && entities.into_iter().any(is_first);
    if has_entity { without_entities(all) } else { None }
}
