//! Which class is an object for? This is about what is there before anything is made of it.

use std::borrow::Cow;
use std::cell::Cell;
use std::cmp::Reverse;
use std::ops::Range;

use boltjson::__open::{Ahead, mistake};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyNotImplemented, PyString};

use super::Typed;
use crate::typed::inside::Known;
use crate::typed::maker::making::call;
use crate::typed::maker::problem::{Problem, Result, unfit, user};
use crate::typed::maker::trial::{Changes, Choosing, Contest};
use crate::typed::plan::{Choice, Mode, Object, Several, Want};

/// What there is to say about an object for each of the classes that it could be for.
#[derive(Default)]
pub(super) struct Room {
    /// Which members are there.
    pub(super) seen: Vec<u64>,
    /// Is everything about them exactly as it should be, and if not, is it possible at all?
    pub(super) fits: Vec<(bool, bool)>,
    /// How many of them have a name in another style.
    pub(super) names: Vec<Changes>,
}

thread_local! {
    /// To ask for this memory again for each small document would take longer than reading it.
    pub(super) static ROOM: Cell<Room> =
        const { Cell::new(Room { seen: Vec::new(), fits: Vec::new(), names: Vec::new() }) };
}

/// An object that could be for several classes. This is where it starts and where that member ends,
/// so all others with the same text there are for the same class.
pub(super) struct Tagged {
    pub(super) want: Want,
    pub(super) place: Range<usize>,
    pub(super) class: Want,
}

impl Tagged {
    /// So many of them are kept, and the text can be so long.
    const MOST: usize = 6;
    const LONGEST: usize = 64;
}

/// What there is to see in an object before it is read.
#[derive(Default)]
pub(super) struct Look {
    pub(super) count: usize,
    /// Which kinds of values there are, one bit for each.
    pub(super) kinds: u8,
    /// What the value of the first member starts with.
    pub(super) first: Option<u8>,
}

/// The class that one of the members tells, or the name and the text of a value that is for none of
/// them.
pub(super) type Told = std::result::Result<Want, (String, String)>;

/// What the value of such a member says, and if it is exactly one of the known ones.
fn told_by(py: Python<'_>, several: &Several, name: &[u8], written: &[u8]) -> Result<(Told, bool)> {
    let value = without_escapes(written);
    let classes = several.tag.as_ref().map(|(_, classes)| classes);
    let find = |value: &[u8]| classes?.find_exact(value);
    let mut class = find(&value);
    let is_exact = class.is_some();
    if let (None, Some(which)) = (class, &several.which) {
        let found = call(which.bind(py), PyBytes::new(py, written))?;
        let found = found.cast::<PyString>().ok().map(|found| found.to_str());
        class = find(found.transpose()?.unwrap_or_default().as_bytes());
    }
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    Ok((class.ok_or_else(|| (text(name), text(&value))), is_exact))
}

pub(crate) fn count_of(seen: &[u64]) -> u32 {
    seen.iter().map(|word| word.count_ones()).sum()
}

/// Are all bits of `needed` there?
pub(super) fn has_all(seen: &[u64], needed: &[u64]) -> bool {
    seen.iter().zip(needed).all(|(seen, bits)| seen & bits == *bits)
}

/// The class that knows most of the members, if there is only one.
pub(super) fn nearest(best: (u32, Option<Want>), count: u32, class: Want) -> (u32, Option<Want>) {
    match count.cmp(&best.0) {
        std::cmp::Ordering::Greater => (count, Some(class)),
        std::cmp::Ordering::Equal => (count, None),
        std::cmp::Ordering::Less => best,
    }
}

/// Two of the bits in `Choice::kinds`.
pub(crate) const LIST: u8 = 1 << 5;

pub(crate) const OBJECT: u8 = 1 << 6;

/// Which kind of value this is, as one of the bits in `Choice::kinds`.
pub(crate) fn kind_of(value: &[u8]) -> u8 {
    match value.first() {
        Some(b'n') => 1,
        Some(b't' | b'f') => 1 << 1,
        Some(b'"') => 1 << 4,
        Some(b'[') => LIST,
        Some(b'{') => OBJECT,
        _ if value.iter().any(|byte| matches!(byte, b'.' | b'e' | b'E')) => 1 << 3,
        _ => 1 << 2,
    }
}

/// What a list or an object starts with. It can also be in a string.
fn bracket_of(value: &[u8]) -> Option<u8> {
    let text = match value {
        [b'"', text @ .., b'"'] if mistake(text).is_none() => text.trim_ascii_start(),
        text => text,
    };
    text.first().copied()
}

/// The text of a value as somebody would write it who only uses the escapes that are needed.
pub(crate) fn without_escapes(value: &[u8]) -> Cow<'_, [u8]> {
    if value.first() == Some(&b'"')
        && value.contains(&b'\\')
        && let Ok(text) = boltjson::from_slice::<String>(value)
    {
        return Cow::Owned(format!("\"{text}\"").into_bytes());
    }
    Cow::Borrowed(value)
}

impl<'py, 'p> Typed<'py, 'p> {
    /// Does one of the members say which class this is for? With its place in the document, this is
    /// all that it takes. If it does not say it exactly as it should be written, the second value
    /// is false.
    ///
    /// The first one says it. If another one says something else, then that is wrong. But pydantic
    /// takes the last one, and what is right for it has to stay right with `repair=True`. Only
    /// then, names in another style count as well, if there is no right one.
    pub(super) fn told(
        &self,
        several: &Several,
        ahead: &mut dyn Ahead,
    ) -> Result<Option<(Told, bool)>> {
        let Some((tag, _)) = &several.tag else { return Ok(None) };
        let (mut told, mut is_right) = (None, false);
        while let Some((name, value)) = ahead.member() {
            let Some(is_loose) = tag.find(name).map(|tag| tag.has(Want::LOOSE)) else { continue };
            if self.plan.mode != Mode::Loose {
                if !is_loose {
                    return told_by(self.py, several, name, value).map(Some);
                }
            } else if !is_right || !is_loose && several.is_asked() {
                let (class, is_exact) = told_by(self.py, several, name, value)?;
                (told, is_right) = (Some((class, is_exact && !is_loose)), !is_loose);
            }
        }
        Ok(told)
    }

    /// Looks over the members of an object that could be for several classes, or for `only` one of
    /// them. What each class has to say about them is in `Choosing` then.
    #[inline(always)]
    pub(super) fn look_over(
        &mut self,
        several: &Several,
        only: Option<usize>,
        ahead: &mut dyn Ahead,
    ) -> Look {
        let (choices, words) = (&several.choices, several.words);
        let Choosing { room, loose, .. } = &mut **self.choosing.get_or_insert_default();
        if room.fits.capacity() == 0 {
            *room = ROOM.take();
        }
        let Room { seen, fits, names } = room;
        seen.clear();
        seen.resize(words * choices.len(), 0);
        fits.clear();
        fits.resize(choices.len(), (true, true));
        loose.clear();
        let mut look = Look::default();
        while let Some((name, value)) = ahead.member() {
            let value = without_escapes(value);
            let kind = kind_of(&value);
            if look.count == 0 && several.around.is_some() {
                look.first = bracket_of(&value);
            }
            (look.count, look.kinds) = (look.count + 1, look.kinds | kind);
            for (i, choice) in choices.iter().enumerate() {
                if only.is_some_and(|only| only != i) {
                    continue;
                }
                let Some(member) = choice.members.find(name) else { continue };
                let slot = member.slot();
                if member.has(Want::LOOSE) {
                    loose.push((i, slot, kind));
                    continue;
                }
                seen[i * words + slot / 64] |= 1 << (slot % 64);
                let is_one =
                    |texts: &Vec<String>| texts.iter().any(|text| text.as_bytes() == &*value);
                let (fit, possible) = choice.kinds[slot];
                let (is_exact, is_possible) = &mut fits[i];
                *is_possible &= possible & kind != 0;
                *is_exact &= fit & kind != 0
                    && choice.values.iter().all(|(at, texts)| *at != slot || is_one(texts));
            }
        }
        // Names in another style only count if the right ones are not there.
        loose.retain(|&(i, slot, _)| seen[i * words + slot / 64] & 1 << (slot % 64) == 0);
        names.clear();
        names.resize(choices.len(), Changes::default());
        for &(i, slot, kind) in &*loose {
            seen[i * words + slot / 64] |= 1 << (slot % 64);
            // If the class does not need the member, it is also fine without it.
            let is_needed = choices[i].needed[slot / 64] & 1 << (slot % 64) != 0;
            let is_possible = fits[i].1 && choices[i].kinds[slot].1 & kind != 0;
            fits[i] = (fits[i].0 && !is_needed, is_possible);
            names[i] = names[i].and(Changes { all: 1, needed: is_needed as usize });
        }
        look
    }

    /// One of the members has told which class the object is for. `is_first` if this is not the
    /// second try.
    fn class_told(
        &mut self,
        start: usize,
        several: &Several,
        want: Want,
        (told, is_first): (Told, bool),
        ahead: &mut dyn Ahead,
    ) -> Result<Want> {
        let tag = match told {
            // It can only be that one.
            Ok(_) if !is_first => return unfit(want),
            Ok(class) => {
                let place = start..ahead.place();
                // There is no other object like the whole document.
                if start > 0 && place.len() <= Tagged::LONGEST {
                    let tagged = &mut self.choosing.get_or_insert_default().tagged;
                    if tagged.len() < Tagged::MOST {
                        tagged.push(Tagged { want, place, class });
                    }
                }
                return Ok(class);
            }
            Err(tag) => tag,
        };
        // It is for none of the classes, so it can only be a dict.
        let failed = self.choosing.as_ref().map(|choosing| &choosing.failed);
        let has_failed = |dict: Want| failed.is_some_and(|all| all.contains(&(start, dict.node())));
        let mut kinds = 0;
        ahead.go_into(start);
        while let Some((_, value)) = ahead.member() {
            kinds |= kind_of(value);
        }
        let is_right = |&(dict, takes): &(Want, u8)| kinds & !takes == 0 && !has_failed(dict);
        let dict = several.other.filter(is_right).map(|(dict, _)| dict);
        dict.ok_or_else(|| Problem::NoneFits(want, Some(tag)).into())
    }

    /// Finds out which class the object is for that starts at this place.
    pub(super) fn class_of(
        &mut self,
        start: usize,
        several: &Several,
        want: Want,
        was: Option<Want>,
        ahead: &mut dyn Ahead,
    ) -> Result<Want> {
        if self.plan.mode == Mode::Loose {
            return self.best_class_of(start, several, want, was, ahead);
        }
        let place = (start, want.node());
        if let Some(was) = was {
            let choosing = &mut **self.choosing.get_or_insert_default();
            choosing.failed.insert((start, was.node()));
            choosing.news.push(start);
            choosing.settled.remove(&place);
        }
        if let Some(choosing) = &mut self.choosing {
            while choosing.unsure.pop_if(|(at, _)| *at >= start).is_some() {}
            if let Some((class, _)) = choosing.settled.get(&place) {
                return Ok(*class);
            }
        }
        if let Some((told, _)) = self.told(several, ahead)? {
            return self.class_told(start, several, want, (told, was.is_none()), ahead);
        }
        ahead.go_into(start);
        let look = self.look_over(several, None, ahead);
        let (plan, is_careful) = (self.plan, self.plan.mode == Mode::Careful);
        let Choosing { room, failed, inside, news, contests, unsure, .. } =
            &mut **self.choosing.get_or_insert_default();
        let Room { seen, fits, names } = room;
        let is_left = |class: Want| failed.is_empty() || !failed.contains(&(start, class.node()));
        let dict = several.other.filter(|&(dict, _)| is_left(dict));
        let choices = several.choices.iter().enumerate();
        let count = |i: usize| count_of(&seen[i * several.words..][..several.words]);
        // Those in another style are only a reason to doubt.
        let right = |i: usize| count(i) - names[i].all as u32;
        let is_exact = |&(i, choice): &(usize, &Choice)| {
            let seen = &seen[i * several.words..][..several.words];
            fits[i].0 && has_all(seen, &choice.needed) && is_left(choice.want)
        };
        // As it is, the object could be for these.
        let exact = || choices.clone().filter(is_exact).map(|(i, _)| i);
        let all = |i: usize| (i, count(i));
        let first = exact().map(|i| (i, right(i))).max_by_key(|&(_, count)| count);
        let is_unsure = first.is_some_and(|first| match is_careful {
            true => several.is_unsure(seen, first, (0..several.choices.len()).map(all)),
            false => several.is_unsure(seen, first, exact().map(all)),
        });
        let (mut most, mut looked) = (0, Vec::new());
        if is_unsure {
            // What is inside of the members counts as well.
            let all: Vec<_> =
                if is_careful { (0..several.choices.len()).collect() } else { exact().collect() };
            let wants: Vec<_> = all.iter().map(|&i| several.choices[i].want).collect();
            let (right, others) = inside.look(plan, ahead, failed, start, &wants);
            most = others.iter().map(|known| known.names).max().unwrap_or(0);
            looked = all.into_iter().zip(right.iter().copied()).collect();
            if exact().nth(1).is_some() {
                let (place, known) = (start..ahead.place(), news.len());
                let (want, before) = (want.node(), Changes::default());
                Contest { place, want, known, before, is_sound: false }.begin(contests);
            }
        } else if is_careful {
            most = (0..several.choices.len()).map(count).max().unwrap_or(0);
        }
        // The best one knows the most of the object, and has as few other members as possible.
        let known = |i: usize| match looked.binary_search_by_key(&i, |(at, _)| *at) {
            Ok(at) => looked[at].1,
            // None of them keeps other members, so nobody is better at that.
            Err(_) => Known::new(&several.choices[i].members, right(i), true),
        };
        let rank = |&i: &usize| (known(i).rank(), Reverse(i));
        let takes_all = dict.is_some_and(|(_, takes)| look.kinds & !takes == 0);
        // But a class that knows nothing of it is no better than a dict, where nothing gets lost.
        let is_worth_it = |&best: &usize| known(best).names > 0 || look.count == 0 || !takes_all;
        let best = exact().max_by_key(rank).filter(is_worth_it);
        // Another class could know more of the members, only that not all about them is as it
        // should be. But if nothing gets lost, then the object stays what it is, and this is only
        // clear in the end.
        let is_doubtful = |best| match best {
            Some(best) => known(best).names < most,
            None => dict.is_some_and(|(dict, _)| plan.has_names(dict)),
        };
        if is_careful && is_doubtful(best) {
            unsure.push((start, want.node()));
        }
        let best = best.map(|best| several.choices[best].want);
        if let Some(found) = best.or(dict.map(|(dict, _)| dict)) {
            return Ok(found);
        }
        // If nothing fits, the error is about the class that comes closest, but only the first
        // time.
        let near = |best, (i, choice): (usize, &Choice)| nearest(best, count(i), choice.want);
        let closest = choices.clone().fold((0, None), near).1.or(several.only());
        closest.filter(|_| was.is_none()).ok_or_else(|| Problem::NoneFits(want, None).into())
    }

    /// Could it be that nothing in this object has to be changed? This is only what there is to see
    /// from the outside.
    pub(super) fn can_be_fine(&self, several: &Several, look: &Look) -> bool {
        let Some(choosing) = &self.choosing else { return false };
        let is_exact = |(i, choice): (usize, &Choice)| {
            let Room { seen, fits, .. } = &choosing.room;
            fits[i].0 && has_all(&seen[i * several.words..][..several.words], &choice.needed)
        };
        let takes_all = several.other.is_some_and(|(_, takes)| look.kinds & !takes == 0);
        takes_all || several.choices.iter().enumerate().any(is_exact)
    }

    /// What is fine as it is stays that. So before an object is read as one of several classes,
    /// this finds out what it is without any changes. If it is fine, then it only has to be stepped
    /// over.
    pub(super) fn is_fine(
        &mut self,
        (start, last): (usize, usize),
        several: &Several,
        want: Want,
    ) -> Result<bool> {
        let judge = several.judge.as_ref().filter(|_| several.is_choice());
        let Some(judge) = judge else { return Ok(false) };
        let (choosing, place) =
            (&mut **self.choosing.get_or_insert_default(), (start, want.node()));
        let has_time = choosing.asked / Choosing::MOST_ASKED <= self.text.len();
        // Once is enough.
        if !has_time || choosing.failed.contains(&place) {
            return Ok(false);
        }
        let value = judge.bind(self.py).call1((self.text_of(start, last),)).map_err(user)?;
        let choosing = &mut **self.choosing.get_or_insert_default();
        if value.is(&*PyNotImplemented::get(self.py)) {
            choosing.asked += last - start;
            choosing.failed.insert(place);
            return Ok(false);
        }
        // Nobody knows which class this is.
        (choosing.ready, choosing.chosen) = (Some(value.unbind()), None);
        if several.wants_list() {
            // See `decide_on`.
            self.changed();
        }
        Ok(true)
    }

    /// The object that starts at the first place, if the last one of its members ends at the second
    /// one.
    pub(super) fn text_of(&self, start: usize, last: usize) -> Bound<'py, PyBytes> {
        let rest = self.text.get(last..).unwrap_or_default();
        let spaces = rest.iter().take_while(|byte| byte.is_ascii_whitespace()).count();
        PyBytes::new(self.py, self.text.get(start..last + spaces + 1).unwrap_or_default())
    }

    pub(super) fn several(&self, want: Want) -> Option<&'p Several> {
        match &self.plan.node(want).object {
            Object::Several(several) => Some(several),
            _ => None,
        }
    }
}
