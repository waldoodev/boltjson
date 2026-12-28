//! Reading an object as several classes, and keeping the best of them. This is only for `repair=True`.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::ops::Range;

use boltjson::__open::{Ahead, Maker};
use pyo3::prelude::*;

use super::{Typed, Value};
use crate::typed::inside;
use crate::typed::inside::{Failed, Inside, Known};
use crate::typed::losses::{Became, Losses};
use crate::typed::maker::choosing::{OBJECT, ROOM, Room, Tagged, count_of, has_all, nearest};
use crate::typed::maker::problem::{Problem, Result, unfit, user};
use crate::typed::plan::{Choice, Mode, Object, Several, Want};

#[derive(Default)]
pub(super) struct Choosing<'p> {
    /// Some objects where a member has said which class they are for.
    pub(super) tagged: Vec<Tagged>,
    /// Memory for `look_over`.
    pub(super) room: Room,
    pub(super) inside: Inside<'p>,
    /// Members with a name in another style: the class, the member, and the kind of the value.
    pub(super) loose: Vec<(usize, usize, u8)>,
    /// For each member with such a name that has not ended yet, and that would not have to be
    /// there: how many changes were needed before it.
    optional: Vec<Option<usize>>,
    /// Also those that pydantic would have taken for something else.
    pub(super) failed: Failed,
    /// Where all objects in `failed` start, in the order in which this came out.
    pub(super) news: Vec<usize>,
    /// The objects that have not ended yet, if their class is the best one because of what is
    /// inside. There can also be some that are over.
    pub(super) contests: Vec<Contest>,
    /// The last object was read, but now it turns out that this is a better class for it.
    pub(super) better: Option<Want>,
    /// With `repair=True`: the class of the last object, if it was clear only in the end.
    pub(super) chosen: Option<Want>,
    /// For objects with such names that have not ended yet: which members are there with the right
    /// name.
    pub(super) exact: Vec<Exact>,
    /// The objects that have not ended yet, with `repair=True`.
    trials: Vec<Trial>,
    /// Without any changes: what some objects are, by the place where they start and what was wanted
    /// of them, and if there is a doubt about it. All that is inside of them is clear as well. If
    /// an object around them turns out to be something else, they are read again, and then nobody
    /// has to look at them any more.
    pub(super) settled: HashMap<(usize, u32), (Want, bool)>,
    /// What came out for some of them, by the place where they start and what was wanted of them.
    /// Also where the last member ends. This is for all that are read again because of the objects
    /// around them.
    decided: HashMap<(usize, u32), (Candidate, usize)>,
    /// What the next object is, if this was found out before it is read.
    pub(super) ready: Option<Py<PyAny>>,
    /// So many bytes have been read only to find out that something has to be changed in them.
    pub(super) asked: usize,
    /// So many bytes have been read again to find the best class.
    again: usize,
    /// With `repair=True`, before anything is changed: the objects that have not ended yet, if
    /// there is a class that could know more names in them than the one that they are read as. This
    /// is where they start and what was wanted of them.
    pub(super) unsure: Vec<(usize, u32)>,
    /// What everything inside of these was read as, in the order of the document.
    became: Vec<(usize, Became)>,
}

impl Choosing<'_> {
    /// This is too much, as a multiple of the document. To get there, it takes many objects inside
    /// of each other that all could be for several classes.
    const MOST_AGAIN: usize = 64;
    /// The same for `asked`. This starts with the objects around all others, so it has to end
    /// before there is no time left for those inside.
    pub(super) const MOST_ASKED: usize = 8;

    /// If there is an object around this one that is not over, somebody will want to know it.
    pub(super) fn becomes(&mut self, start: usize, what: Became) {
        if !self.unsure.is_empty() {
            while self.became.pop_if(|(at, _)| *at >= start).is_some() {}
            self.became.push((start, what));
        }
    }
}

impl Drop for Choosing<'_> {
    fn drop(&mut self) {
        /// So many classes are usual.
        const MOST: usize = 256;
        let room = std::mem::take(&mut self.room);
        if room.fits.capacity() <= MOST {
            let _ = ROOM.try_with(|kept| kept.set(room));
        }
    }
}

/// An object whose class depends on what is inside of it. Before that is read, nobody knows if it
/// is what it seems to be.
pub(super) struct Contest {
    /// Where it starts, and where the last one of its members ends.
    pub(super) place: Range<usize>,
    pub(super) want: u32,
    /// How many objects had failed when it was looked at, and how much had been changed by then.
    pub(super) known: usize,
    pub(super) before: Changes,
    /// It has been read as one of the classes already, but another one is better.
    pub(super) is_sound: bool,
}

impl Contest {
    pub(super) fn is_for(&self, start: usize, want: Want) -> bool {
        self.place.start == start && self.want == want.node()
    }

    /// An object is looked at. Those that are over are not needed any more. If there is something
    /// from inside of this one, then it is read again.
    pub(super) fn begin(self, all: &mut Vec<Contest>) {
        let (start, mut is_sound) = (self.place.start, self.is_sound);
        let is_old = |last: &mut Contest| last.place.end <= start || last.place.start >= start;
        while let Some(old) = all.pop_if(is_old) {
            is_sound |= old.is_sound && old.place.start == start && old.want == self.want;
        }
        all.push(Contest { is_sound, ..self });
    }
}

/// So many things have been changed.
#[derive(Clone, Copy, Default)]
pub(super) struct Changes {
    pub(super) all: usize,
    /// Nothing would fit without these. All others only keep something from getting lost, like a
    /// member that does not have to be there and has a name in another style. They are no reason to
    /// prefer another class that takes whatever comes.
    pub(super) needed: usize,
}

impl Changes {
    pub(super) fn and(self, more: Changes) -> Changes {
        Changes { all: self.all + more.all, needed: self.needed + more.needed }
    }

    fn since(self, before: Changes) -> Changes {
        Changes { all: self.all - before.all, needed: self.needed - before.needed }
    }
}

/// A class that an object could be for, and how much has to be changed for that in any case: names
/// that are in another style, for example.
#[derive(Clone, Copy, Default)]
pub(super) struct Candidate {
    pub(super) class: Want,
    pub(super) changes: Changes,
    /// The class would also take the object as it is.
    is_optional: bool,
    /// So many things in it take anything. How good it is depends on the others then.
    vague: u32,
    /// It is the dict of the union.
    is_dict: bool,
}

impl Candidate {
    /// Does it say something if fewer names and values are changed in one of them? Not if it is
    /// only because that one takes whatever comes.
    fn is_like(&self, other: &Candidate) -> bool {
        self.vague == other.vague && !self.is_dict && !other.is_dict
    }
}

/// How good a class seems to be for an object before that is read: is everything possible, how many
/// members does it know, also of what is inside, how many objects would get lost, would it be fine
/// without any changes, and what tells the classes apart if only that is changed what has to be?
/// Only if the first three are the same, the number of changes counts.
type Rank = (bool, u32, Reverse<u32>, bool, inside::Rank);

/// An object that is being read with `repair=True`.
///
/// Values can be changed then, so several classes could take it. It is for the one where the fewest
/// changes are needed, and if that is the same, for the one with the fewest changes at all. To find
/// out which one that is, it is read as each of them, until there is one where nothing has to be
/// changed.
pub(super) struct Trial {
    pub(super) start: usize,
    /// Where the last one of its members ends.
    pub(super) last: usize,
    pub(super) want: Want,
    /// How much had been changed before it, and how many members were in `Choosing::optional`.
    before: Changes,
    optional: usize,
    now: Candidate,
    /// All that come after this one. The next one is at the end.
    pub(super) others: Vec<Candidate>,
    /// The best one so far, with all of its changes, and what the object is then.
    pub(super) best: Option<(Candidate, Changes, Py<PyAny>)>,
    /// It was read to its end, but there could be a better one.
    is_judged: bool,
    /// Was there more than one that seemed to be just as good?
    is_compared: bool,
    /// It could still become something else, or one of the objects around it.
    is_open: bool,
    /// If pydantic decides about it in the end, a class only counts if pydantic also takes the
    /// object for that one.
    is_checked: bool,
}

impl Trial {
    /// With so many changes for the class that comes now, is it no better than the best one so far?
    fn is_worse(&self, changes: Changes) -> bool {
        self.best.as_ref().is_some_and(|(best, fewest, _)| {
            let is_like = best.is_like(&self.now);
            let count = |it: Changes| (it.needed, if is_like { it.all } else { 0 });
            count(changes) >= count(*fewest)
        })
    }

    /// Could one of the others need fewer changes than these?
    fn could_be_better(&self, changes: Changes) -> bool {
        changes.needed > 0 && !self.others.is_empty()
            || changes.all > 0 && self.others.iter().any(|other| other.is_like(&self.now))
    }
}

/// One bit for each member of the object at this place, if it is read as what this node says.
pub(super) struct Exact {
    pub(super) place: Range<usize>,
    pub(super) node: u32,
    pub(super) slots: Box<[u64]>,
}

impl<'py, 'p> Typed<'py, 'p> {
    /// The same with `repair=True`, where several classes could take the object, see `Trial`.
    pub(super) fn best_class_of(
        &mut self,
        start: usize,
        several: &Several,
        want: Want,
        was: Option<Want>,
        ahead: &mut dyn Ahead,
    ) -> Result<Want> {
        if let Some(next) = self.next_class(start, want, was) {
            return Ok(next);
        }
        let told = self.told(several, ahead)?;
        ahead.go_into(start);
        let only = told.as_ref().and_then(|(told, _)| several.place(*told.as_ref().ok()?));
        let (look, plan) = (self.look_over(several, only, ahead), self.plan);
        // If a member tells which class it is, then this is the same with and without changes. But
        // pydantic also takes some values that are written in another way.
        let is_told = told.as_ref().is_some_and(|(_, is_exact)| *is_exact);
        if was.is_none()
            && (several.is_asked() || !is_told && self.can_be_fine(several, &look))
            && self.is_fine((start, ahead.place()), several, want)?
        {
            return Ok(Want::READY);
        }
        let Choosing { room, failed, inside, news, contests, .. } =
            &mut **self.choosing.get_or_insert_default();
        let Room { seen, fits, names } = room;
        let is_left = |class: Want| !failed.contains(&(start, class.node()));
        let wants_list = several.wants_list();
        // What has to be changed in any case if it is for this class.
        let candidate = |i: usize| {
            let (seen, choice) = (&seen[i * several.words..][..several.words], &several.choices[i]);
            let missing = seen.iter().zip(&choice.needed).map(|(seen, bits)| bits & !seen);
            let missing = missing.map(|bits| bits.count_ones() as usize).sum::<usize>();
            let changes = names[i].and(Changes { all: missing, needed: missing });
            Candidate { class: choice.want, changes, ..Candidate::default() }
        };
        let unchanged = |class: Want| Candidate { class, ..Candidate::default() };
        let unchanged_dict = |dict: Want| Candidate { is_dict: true, ..unchanged(dict) };
        let dict = several.other.filter(|&(dict, _)| is_left(dict));
        let takes_all = dict.is_some_and(|(_, takes)| look.kinds & !takes == 0);
        let dict = dict.map(|(dict, _)| dict);
        if let Some((told, is_exact)) = told {
            // One of the members tells which class it is, and then it can only be that one. But if
            // this was written in another way, it can also be a dict. And pydantic may see all of
            // it in another way.
            let dict = dict.filter(|_| !is_exact || several.is_asked());
            let class = told.as_ref().ok().filter(|class| is_left(**class));
            let class =
                class.map(|&class| several.place(class).map_or(unchanged(class), candidate));
            let has_more = class.is_some() && dict.is_some();
            let best: Vec<_> =
                class.into_iter().chain(dict.filter(|_| takes_all).map(unchanged_dict)).collect();
            if best.is_empty() {
                let place = (start, ahead.place());
                if let Some(dict) = dict
                    && self.is_taken_for(place, several, dict)?
                {
                    // A dict of pydantic also takes some values that are written in another way.
                    // Then there is nothing wrong with the tag, only with something else.
                    return Ok(self.begin(place, want, vec![unchanged_dict(dict)], true));
                }
                told.map_err(|tag| Problem::NoneFits(want, Some(tag)))?;
                return unfit(want);
            }
            return Ok(self.begin((start, ahead.place()), want, best, has_more));
        }
        // Is this object only there for the one value in it?
        let around = several.around.filter(|(_, bracket)| {
            look.count == 1 && seen.iter().all(|bits| *bits == 0) && look.first == Some(*bracket)
        });
        // If nobody knows anything of that value either, then it is no better than the object
        // itself, but it can be the only way. Nobody looks into a string here.
        let is_easy = |choice: &Choice| {
            let needs_nothing = choice.at_least.iter().all(|bits| *bits == 0);
            needs_nothing && !plan.node(choice.want).object.refuses() && is_left(choice.want)
        };
        // Next to a dict, this one name can also be data. So it has to be something that the dict
        // does not take, and that a class knows.
        let has_dict = several.other.is_some();
        let around = around.filter(|_| {
            wants_list
                || !has_dict && look.kinds & OBJECT == 0
                || !has_dict && !several.choices.iter().any(is_easy)
                || !takes_all
                    && inside.names_for(plan, ahead, (start, true), &[want], false).0[0].names > 0
        });
        let around = around.and_then(|(inside, _)| inside);
        let is_around = around.is_some();
        let (mut ranked, mut closest) = (Vec::new(), (0, None));
        for (i, choice) in several.choices.iter().enumerate() {
            let seen = &seen[i * several.words..][..several.words];
            let count = count_of(seen);
            let keeps_all = look.count == 0 || plan.node(choice.want).object.keeps_all();
            let known = |names: u32| Known::new(&choice.members, names, keeps_all);
            let lost = known(count).lost;
            // A class that needs nothing is fine with any object. But if this one is only there for
            // the value in it, or for a list with nothing else in it, then it is not for a class
            // that knows nothing of it.
            let is_nothing = wants_list && lost > 0;
            let is_fine = has_all(seen, &choice.at_least) && !is_around && !is_nothing;
            if is_fine && is_left(choice.want) {
                let (fits, is_possible) = fits[i];
                let is_exact = fits && has_all(seen, &choice.needed);
                let usual = known(count - (names[i].all - names[i].needed) as u32);
                let rank: Rank = (is_possible, count, Reverse(lost), is_exact, usual.rank());
                ranked.push((rank, i));
            }
            closest = nearest(closest, count, choice.want);
        }
        let first = ranked.iter().map(|&(rank, i)| (rank.0, rank.1, i)).max();
        // The values of a dict can also be classes, and then something in them can get lost.
        let has_names = dict.is_some_and(|dict| plan.has_names(dict));
        let is_unsure = has_names
            || first.is_some_and(|(is_possible, count, first)| {
                let others = ranked.iter().filter(|(rank, _)| rank.0 == is_possible);
                several.is_unsure(seen, (first, count), others.map(|&(rank, i)| (i, rank.1)))
                    || several.is_deep && names.iter().any(|names| names.all > 0)
            });
        let (mut vague, mut of_dict) = (vec![0; several.choices.len()], None);
        if is_unsure {
            // What is inside of the members counts as well.
            let wants = ranked.iter().map(|&(_, i)| several.choices[i].want);
            let wants: Vec<_> = wants.chain(dict.filter(|_| has_names)).collect();
            let (usual, all) = inside.look(plan, ahead, failed, start, &wants);
            of_dict = all.get(ranked.len()).map(|all| (all.names, Reverse(all.lost)));
            for ((rank, i), (usual, all)) in ranked.iter_mut().zip(usual.iter().zip(all)) {
                rank.0 &= !all.is_wrong;
                (rank.1, rank.2, rank.4) = (all.names, Reverse(all.lost), usual.rank());
                vague[*i] = all.vague;
            }
        }
        ranked.sort_by_key(|&(rank, _)| Reverse(rank));
        if is_unsure && ranked.len() + dict.is_some() as usize > 1 {
            let (place, known) = (start..ahead.place(), news.len());
            let (want, before) = (want.node(), self.changes.get());
            Contest { place, want, known, before, is_sound: false }.begin(contests);
        }
        // Those that know most of the members come first, so nothing gets lost.
        let first = ranked.first().map(|(rank, _)| (rank.0, rank.1, rank.2));
        let is_first = |(rank, _): &&(Rank, usize)| Some((rank.0, rank.1, rank.2)) == first;
        let candidate = |i: usize| Candidate { vague: vague[i], ..candidate(i) };
        let mut best: Vec<_> =
            ranked.iter().take_while(is_first).map(|&(_, i)| candidate(i)).collect();
        if let Some(inside) = around.filter(|&inside| is_left(inside)) {
            // If a list is wanted, there is no other way to see this. And a class that needs
            // nothing would also be fine with the object as it is.
            let is_optional = !wants_list && several.needs_nothing();
            let changes = Changes { all: 1, needed: !is_optional as usize };
            best = vec![Candidate { changes, is_optional, ..unchanged(inside) }];
        } else if let Some(dict) = dict {
            if look.count > 0 && first.is_some_and(|(_, known, _)| known == 0) {
                // A class that knows nothing of it is no better than a dict, where nothing gets
                // lost.
                best.clear();
            }
            // Which class would it be without any changes? The dict comes after that one, but only
            // if the class knows something of it.
            let usual = ranked.iter().filter(|(rank, _)| rank.3);
            let usual = usual.max_by_key(|&&(rank, i)| (rank.4, Reverse(i)));
            let knows_nothing = usual.is_some_and(|(rank, _)| rank.4.1 == 0) && look.count > 0;
            let first = first.map(|(_, known, lost)| (known, lost));
            let takes_all = takes_all && of_dict.is_none_or(|of_dict| Some(of_dict) >= first);
            if best.is_empty() || takes_all && knows_nothing {
                best.insert(0, unchanged_dict(dict));
            } else if takes_all && usual.is_none_or(|usual| is_first(&usual)) {
                best.push(Candidate { vague: 1, ..unchanged_dict(dict) });
            }
        }
        if best.is_empty() && was.is_none() && !is_around {
            // Nothing fits. The error is about the class that comes closest, but once is enough.
            let only = several.only().filter(|_| !wants_list);
            let closest = closest.1.or(only).and_then(|class| several.place(class));
            best.extend(closest.map(candidate));
        }
        if best.is_empty() {
            return match wants_list {
                true => unfit(want),
                false => Err(Problem::NoneFits(want, None).into()),
            };
        }
        // Pydantic also has to agree if this is the last one that is left.
        Ok(self.begin((start, ahead.place()), want, best, several.is_choice()))
    }

    /// The object at this place, if it has not ended yet. Everything inside of it was read in vain.
    pub(super) fn trial_at(&mut self, start: usize) -> Option<&mut Trial> {
        let trials = &mut self.choosing.as_mut()?.trials;
        while trials.pop_if(|trial| trial.start > start).is_some() {}
        trials.last_mut().filter(|trial| trial.start == start)
    }

    /// Goes on with an object that was read already. There is nothing if nobody knows yet what to
    /// do with it, or if nothing of what was tried fits.
    fn next_class(&mut self, start: usize, want: Want, was: Option<Want>) -> Option<Want> {
        let Some(was) = was else {
            let decided = &self.choosing.get_or_insert_default().decided;
            let &(now, last) = decided.get(&(start, want.node()))?;
            return Some(self.begin((start, last), want, vec![now], false));
        };
        let trial = self.trial_at(start);
        let is_judged = trial.is_some_and(|trial| std::mem::take(&mut trial.is_judged));
        let choosing = &mut **self.choosing.get_or_insert_default();
        if !is_judged && choosing.failed.insert((start, was.node())) {
            choosing.news.push(start);
        }
        // There are none without `repair=True`, because then nothing can be better than what fits.
        let trial = choosing.trials.last_mut()?;
        choosing.optional.truncate(trial.optional);
        if trial.best.is_some() {
            choosing.again += trial.last - trial.start;
            if choosing.again / Choosing::MOST_AGAIN > self.text.len() {
                // There is no time for more.
                trial.others.clear();
            }
        }
        self.changes.set(trial.before);
        if trial.best.is_none() && trial.others.iter().any(|other| other.vague > 0) {
            // It was only as good as this one, which does not fit. So now there could be better
            // ones.
            trial.others.clear();
        }
        let next = trial.others.pop().or_else(|| trial.best.take().map(|(best, ..)| best));
        let Some(next) = next else {
            choosing.trials.pop();
            return None;
        };
        trial.now = next;
        self.changes.set(trial.before.and(next.changes));
        Some(next.class)
    }

    /// An object is going to be read as the first one of these. Its place goes to the end of its
    /// last member. If it `has_more`, there are others that could be tried if none of these fits.
    pub(super) fn begin(
        &mut self,
        (start, last): (usize, usize),
        want: Want,
        mut best: Vec<Candidate>,
        has_more: bool,
    ) -> Want {
        let has_time = self.has_time();
        let Choosing { trials, optional, .. } = &mut **self.choosing.get_or_insert_default();
        if !has_time {
            best.truncate(1);
        }
        best.reverse();
        let now = best.pop().expect("there is at least one");
        let before = self.changes.get();
        self.changes.set(before.and(now.changes));
        trials.push(Trial {
            start,
            last,
            want,
            before,
            optional: optional.len(),
            now,
            is_judged: false,
            is_compared: !best.is_empty(),
            is_open: has_more || trials.last().is_some_and(|trial| trial.is_open),
            is_checked: has_more,
            others: best,
            best: None,
        });
        now.class
    }

    /// Is there time to read something again, only to find out what is best?
    fn has_time(&self) -> bool {
        let again = self.choosing.as_ref().map_or(0, |choosing| choosing.again);
        again / Choosing::MOST_AGAIN <= self.text.len()
    }

    /// All members of an object are there. Returns the object if nothing has to be made of them any
    /// more.
    #[inline(always)]
    pub(super) fn ends(&mut self, want: Want) -> Result<Value<'py>> {
        if self.plan.mode == Mode::Loose { self.compare(None, want) } else { Ok(None) }
    }

    /// This is what has been made of them.
    #[inline(always)]
    pub(super) fn made(&mut self, value: Value<'py>, want: Want) -> Result<Value<'py>> {
        match value {
            Some(value) if self.plan.mode == Mode::Loose => self.compare(Some(value), want),
            _ => Ok(value),
        }
    }

    /// Compares an object with what it was as other classes. If something had to be changed for
    /// this one, the next one could be better. In the end, returns the best one.
    ///
    /// This is called twice for each object: before there is a value, because nothing has to be
    /// made of it if it is not the best one, and then with the value.
    #[inline(never)]
    fn compare(&mut self, value: Value<'py>, want: Want) -> Result<Value<'py>> {
        let trials = self.choosing.as_ref().map_or(&[][..], |choosing| &choosing.trials);
        // Those that can only be for one thing are not in there.
        let Some(trial) = trials.last().filter(|trial| trial.now.class.node() == want.node())
        else {
            return Ok(value);
        };
        let mut changes = self.changes.get().since(trial.before);
        if trial.now.is_optional {
            changes.needed = 0;
        }
        let is_worse = trial.is_worse(changes);
        self.changes.set(trial.before.and(changes));
        if !is_worse && let Some(value) = &value {
            self.has_to_be_taken(value, want)?;
        }
        let Some(trial) = self.choosing.as_mut().and_then(|choosing| choosing.trials.last_mut())
        else {
            return Ok(value);
        };
        let is_open = value.is_some() && trial.could_be_better(changes);
        if is_worse && !trial.others.is_empty() || is_open {
            if let Some(value) = value.filter(|_| !is_worse) {
                trial.best = Some((trial.now, changes, value.unbind()));
            }
            trial.is_judged = true;
            return Err(Problem::Worse(want).into());
        }
        if is_worse && let Some((best, fewest, object)) = trial.best.take() {
            trial.now = best;
            self.changes.set(trial.before.and(fewest));
            return self.decide_on(object.into_bound(self.py));
        }
        match value {
            Some(value) => self.decide_on(value),
            None => Ok(None),
        }
    }

    /// A member with a name in another style comes next. If it does not have to be there, then
    /// nothing that is changed in it is needed.
    pub(super) fn begins_loosely(&mut self, object: Want, member: Want) {
        let is_optional = !self.plan.node(object).needs(member);
        let needed = is_optional.then(|| self.changes.get().needed);
        self.choosing.get_or_insert_default().optional.push(needed);
    }

    /// This is the end of it.
    #[cold]
    #[inline(never)]
    pub(super) fn ends_loosely(&mut self) {
        let before = self.choosing.as_mut().and_then(|choosing| choosing.optional.pop());
        if let Some(needed) = before.flatten() {
            self.changes.set(Changes { needed, ..self.changes.get() });
        }
    }

    /// It is clear now what the innermost object is.
    fn decide_on(&mut self, value: Bound<'py, PyAny>) -> Result<Value<'py>> {
        if let Some(choosing) = &mut self.choosing
            && let Some(trial) = choosing.trials.pop()
        {
            if choosing.trials.last().is_none_or(|around| !around.is_open) {
                choosing.decided.clear();
            } else if trial.is_compared {
                let place = (trial.start, trial.want.node());
                choosing.decided.insert(place, (trial.now, trial.last));
            }
            choosing.chosen = Some(trial.now.class);
            if self.several(trial.want).is_some_and(Several::wants_list) {
                // This is the same for all classes that it could be for, but not for what is around
                // it.
                self.changed();
            }
        }
        Ok(Some(value))
    }

    /// Pydantic decides about these classes in the end. Would it take the object for this one if
    /// nothing in it is changed?
    fn is_taken_for(
        &mut self,
        (start, last): (usize, usize),
        several: &Several,
        class: Want,
    ) -> Result<bool> {
        let Some((function, _)) = several.asked.as_ref().filter(|_| self.has_time()) else {
            return Ok(false);
        };
        self.choosing.get_or_insert_default().again += last - start;
        let question = (self.text_of(start, last), self.plan.number_of(class));
        let answer = function.bind(self.py).call1(question);
        match answer.and_then(|answer| answer.is_truthy()).map_err(user) {
            Err(error) if self.is_unfit(&error) => Ok(false),
            answer => answer,
        }
    }

    /// What is inside of an object has told which class it is for. But if some of that did not fit
    /// after all, and was read as something else, then another class can be better.
    pub(super) fn is_still_best(
        &mut self,
        start: usize,
        want: Want,
        now: Want,
        ahead: &mut dyn Ahead,
    ) -> Result<()> {
        let (has_time, several) = (self.has_time(), self.several(want));
        let (Some(choosing), Some(several)) = (&mut self.choosing, several) else { return Ok(()) };
        let Choosing { contests, news, chosen, decided, .. } = &mut **choosing;
        while contests.pop_if(|last| last.place.start > start).is_some() {}
        let Some(contest) = contests.pop_if(|last| last.is_for(start, want)) else {
            return Ok(());
        };
        let is_new = has_time && news[contest.known..].iter().any(|&at| at > start);
        let now = if self.plan.mode == Mode::Loose { chosen.take() } else { Some(now) };
        let Some(now) = now.filter(|_| is_new) else { return Ok(()) };
        // Which one would it be if it was only read now?
        let place = (start, want.node());
        let known = decided.remove(&place);
        let changes = self.changes.replace(contest.before);
        let best = self.class_of(start, several, want, None, ahead)?;
        let Some(choosing) = &mut self.choosing else { return Ok(()) };
        // If there is more than one class left, there is a new contest for this object now.
        let again = choosing.contests.pop_if(|last| last.is_for(start, want));
        // Those that are just as good as this one could need fewer changes.
        let so_far = changes.since(contest.before);
        let is_open = choosing.trials.last().is_some_and(|trial| trial.could_be_better(so_far));
        if best.node() == now.node() && !is_open {
            // It stays what it is.
            choosing.trials.pop();
            choosing.decided.extend(known.map(|known| (place, known)));
            self.changes.set(changes);
            return Ok(());
        }
        choosing.again += contest.place.len();
        choosing.better = Some(best);
        choosing.contests.extend(again.map(|again| Contest { is_sound: true, ..again }));
        Err(Problem::Beaten(want).into())
    }

    /// With `repair=True`, before anything is changed: this is the end of an object that was read
    /// as one of several classes. Does another one know more names than those that are left of it?
    pub(super) fn is_too_little_left(
        &mut self,
        start: usize,
        want: Want,
        now: Want,
        ahead: &mut dyn Ahead,
    ) -> Result<bool> {
        let (plan, several) = (self.plan, self.several(want));
        let (Some(choosing), Some(several)) = (&mut self.choosing, several) else {
            return Ok(false);
        };
        let Choosing { inside, unsure, became, .. } = &mut **choosing;
        while unsure.pop_if(|(at, _)| *at > start).is_some() {}
        if unsure.pop_if(|last| *last == (start, want.node())).is_none() {
            return Ok(false);
        }
        let classes: Vec<_> = several.choices.iter().map(|choice| choice.want).collect();
        let mut losses = Losses::new(plan, self.text, inside, ahead, became);
        let is_worse = losses.is_worse(start, now, &classes)?;
        if unsure.is_empty() {
            became.clear();
        }
        Ok(is_worse)
    }

    /// This is what has become of the innermost object as this class, with some changes. If
    /// pydantic decides in the end, it could still take it for something else. Then a name that is
    /// right for the class could be wrong there.
    fn has_to_be_taken(&mut self, value: &Bound<'py, PyAny>, class: Want) -> Result<()> {
        let (has_time, plan) = (self.has_time(), self.plan);
        let Some(choosing) = &mut self.choosing else { return Ok(()) };
        let Some(trial) = choosing.trials.last_mut() else { return Ok(()) };
        let Object::Several(several) = &plan.node(trial.want).object else { return Ok(()) };
        let Some((_, function)) = &several.asked else { return Ok(()) };
        if !trial.is_checked {
            return Ok(());
        }
        if !has_time {
            // It could be something else then, so this is better than a guess.
            return Err(Problem::Unasked(class).into());
        }
        choosing.again += trial.last - trial.start;
        let answer = function.bind(self.py).call1((value, plan.number_of(class)));
        match answer.and_then(|answer| answer.is_truthy()).map_err(user)? {
            true => Ok(()),
            false => Err(Problem::Refused(class).into()),
        }
    }
}
