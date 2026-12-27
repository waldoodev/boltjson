//! Finds out how much of an object some classes know, also of everything that is inside of it.
//!
//! The best class for an object is the one that knows the most of it, because then as little as
//! possible gets lost. Often, the members of the object itself are enough to see that. But for
//! `Page[User] | Page[Admin]` they are the same, and only what is inside of them can tell which one
//! is meant.
//!
//! Something that takes whatever comes, like `Any`, says nothing about what is meant. So it counts
//! as much as the best one of the others, and never more, however much there is inside.

use std::cmp::Reverse;
use std::collections::HashSet;

use boltjson::__open::Ahead;

use crate::typed::maker::{LIST, OBJECT, count_of, kind_of, without_escapes};
use crate::typed::plan::{List, Mode, Names, Node, Object, Plan, Want};

/// So many lists and objects inside of each other are looked at.
pub(crate) const DEEPEST: usize = 32;

/// What did not fit: where the object starts, and the node that it was read as.
pub(crate) type Failed = HashSet<(usize, u32)>;

/// How much somebody knows of a value.
#[derive(Clone, Copy, Default)]
pub(crate) struct Known {
    /// It cannot be read as this, because something is missing, or because a value is of another
    /// kind.
    pub is_wrong: bool,
    /// So many members have a name that is known.
    pub names: u32,
    /// So many objects are for a class that knows none of their members. All of that would get
    /// lost.
    pub lost: u32,
    /// So many values are for something that takes any names. It is only as good as what the others
    /// know of the same values.
    pub vague: u32,
    /// So many members of the classes are not there.
    missing: u32,
}

/// How good something is for a value. If this can be read at all, then the number of names is what
/// counts. The others are only for those that know the same number of them.
pub(crate) type Rank = (bool, u32, Reverse<u32>, Reverse<u32>, Reverse<u32>);

impl Known {
    /// A class knows so many members of an object. If it knows none of them, then all of it gets
    /// lost, unless it keeps what it does not know.
    pub fn new(members: &Names, names: u32, keeps_all: bool) -> Self {
        let missing = (members.members() as u32).saturating_sub(names);
        let lost = (names == 0 && !keeps_all) as u32;
        Known { names, missing, lost, ..Known::default() }
    }

    pub fn rank(&self) -> Rank {
        let (names, lost) = (self.names, Reverse(self.lost));
        (!self.is_wrong, names, lost, Reverse(self.vague), Reverse(self.missing))
    }

    fn and(self, other: Known) -> Known {
        Known {
            is_wrong: self.is_wrong || other.is_wrong,
            names: self.names + other.names,
            lost: self.lost + other.lost,
            vague: self.vague + other.vague,
            missing: self.missing + other.missing,
        }
    }

    /// If it could be for both of them, it is for the better one.
    fn or(self, other: Known) -> Known {
        if self.rank() >= other.rank() { self } else { other }
    }

    /// The same for something that takes any names. This is as good, but not as clear. If nobody
    /// knows any of the names, then nothing gets lost there, and it is not clear for the others
    /// either.
    fn vaguely(self) -> Known {
        let (lost, vague) = match self.names {
            0 => (0, self.vague.max(1)),
            _ => (self.lost, self.vague + 1),
        };
        Known { lost, vague, ..self }
    }
}

impl Plan {
    /// What is wanted of an item of a list.
    pub fn item_of(&self, list: Want, index: usize) -> Want {
        if list.is_nobody() {
            return list;
        }
        let item = match &self.node(list).list {
            List::Never => None,
            List::Usual(item, _)
            | List::Models { parts: item, .. }
            | List::Set(item)
            | List::FrozenSet(item)
            | List::Tuple(item)
            | List::Only(item) => Some(item),
            List::Row { items, .. } => items.get(index),
            // There is one for all of them, or one for each.
            List::Raw { items, .. } if items.len() == 1 => items.first(),
            List::Raw { items, .. } => items.get(index),
        };
        item.copied().unwrap_or(Want::NOBODY)
    }

    /// With `repair=True`, an object can stand for a list with only this object in it. So if a list
    /// is wanted, this is what is wanted of the object then.
    fn as_item(&self, want: Want) -> Want {
        if want.is_nobody() || !matches!(self.node(want).object, Object::Never) {
            return want;
        }
        match &self.node(want).list {
            List::Row { .. } => want,
            _ => Some(self.item_of(want, 0)).filter(|item| !item.is_nobody()).unwrap_or(want),
        }
    }

    /// Everything that an object can be if this is wanted.
    fn add_takers(
        &self,
        at: usize,
        want: Want,
        all: &mut Vec<(Taker, Want)>,
        around: &mut Vec<Around>,
    ) {
        if want.is_nobody() {
            return;
        }
        match &self.node(want).object {
            Object::Never => {}
            Object::Several(several) => {
                for choice in &several.choices {
                    self.add_takers(at, choice.want, all, around);
                }
                if let Some((dict, _)) = several.other {
                    all.push((Taker { at, is_other: true, class: 0 }, dict));
                }
                if let Some((Some(dict), bracket)) = several.around
                    && let Some(want) = self.node(dict).object.values()
                {
                    let is_needed = several.wants_list() || !several.needs_nothing();
                    let (is_it, known) = (false, Known::default());
                    let of_dict = several.other.filter(|_| !several.wants_list());
                    let of_dict = of_dict.map_or(0, |(_, takes)| takes);
                    around.push(Around { at, want, bracket, of_dict, is_needed, is_it, known });
                }
            }
            // Somebody else chooses one of these. A dict comes after the classes here as well.
            Object::Raw { parts, .. } | Object::Names(parts) if !parts.classes.is_empty() => {
                for &class in &parts.classes {
                    let is_other = self.node(class).object.values().is_some();
                    all.push((Taker { at, is_other, class: 0 }, class));
                }
            }
            _ => all.push((Taker { at, is_other: false, class: 0 }, want)),
        }
    }
}

/// One of the things that an object can be.
#[derive(Clone, Copy)]
struct Taker {
    /// The number of the want.
    at: usize,
    /// This is the dict that it is if it is for none of the classes of a union.
    is_other: bool,
    /// Which one of the classes this is, see `Level::classes`.
    class: usize,
}

/// With `repair=True`, an object can also be there only for the one value in it.
struct Around {
    /// The number of the want.
    at: usize,
    /// This is what the value is then, and the bracket that it starts with.
    want: Want,
    bracket: u8,
    /// Which kinds of values the dict of the union takes, see `Choice::kinds`. If it takes this one,
    /// then the object is for the dict.
    of_dict: u8,
    /// Nothing is fine with the object itself.
    is_needed: bool,
    /// Could it be true for the object that we are at right now?
    is_it: bool,
    /// What is known of the value.
    known: Known,
}

/// What some classes know of an object.
#[derive(Default)]
pub(crate) struct Inside<'p> {
    below: Below<'p>,
    strict: Vec<Known>,
    usual: Vec<Known>,
    all: Vec<Known>,
    /// What cannot be right, because something inside of it is wrong. With `repair=True`, there is
    /// also what is only wrong as it is.
    wrong: Failed,
    unfit: Failed,
    /// See `names_for`.
    names: Vec<usize>,
    /// So much has been looked at so far, see `is_busy`.
    steps: usize,
}

/// What counts as known?
#[derive(Clone, Copy, PartialEq)]
enum Style {
    /// Only what has the right name.
    Right,
    /// The same after everything is put right that has to be: names in another style if a class
    /// needs the member, and objects that are only there for one value in them.
    Needed,
    /// Also what does not have to be there.
    Any,
}

impl Style {
    /// Does something count that is not as it should be? If not, then there `is_more` in another
    /// style.
    fn counts(self, is_needed: bool, is_more: &mut bool) -> bool {
        let counts = match self {
            Style::Right => false,
            Style::Needed => is_needed,
            Style::Any => true,
        };
        *is_more |= !counts;
        counts
    }
}

impl<'p> Inside<'p> {
    /// Has it looked at more than usual? Then the same objects are looked at again and again, and it
    /// is worth it to remember what came out.
    pub fn is_busy(&self, ahead: &dyn Ahead) -> bool {
        /// So many steps for each byte are usual, and for some more bytes.
        const USUAL: usize = 4;
        const MORE: usize = 256;
        self.steps / USUAL > ahead.size() + MORE
    }

    /// Looks at the object that starts here. Returns what each of these classes knows of it: first
    /// as it is, or with `Mode::Loose`, if only that is changed what has to be. The second one also
    /// counts all other names in another style.
    ///
    /// Nobody can tell from the outside which values can be put right. So for a class that is fine
    /// as it is, and of which nothing more is known with changes, this is the same as without
    /// `repair=True`.
    pub fn look(
        &mut self,
        plan: &'p Plan,
        ahead: &mut dyn Ahead,
        failed: &Failed,
        start: usize,
        classes: &[Want],
    ) -> (&[Known], &[Known]) {
        let Inside { below, strict, usual, all, wrong, unfit, steps, .. } = self;
        let is_loose = plan.mode == Mode::Loose;
        // What is the same for all of the classes can be left out. But then nobody could compare
        // one look with another one where it is not the same for all.
        let (place, is_even) = ((start, true), !is_loose);
        let first = if is_loose { unfit } else { &mut *wrong };
        let how = (Style::Right, Check::Exact);
        let mut walk = Walk::new(plan, &mut *ahead, failed, first, steps, how);
        let mut look = |walk: &mut Walk<'_, 'p>, found: &mut Vec<Known>| {
            walk.is_new = false;
            found.clear();
            found.extend_from_slice(below.look_at(walk, place, classes, DEEPEST, is_even));
            if walk.is_new && walk.has_dicts {
                // What takes anything is only as good as those that can be right. For some of them,
                // it was not clear in time that they cannot. Now it is.
                found.copy_from_slice(below.look_at(walk, place, classes, DEEPEST, is_even));
            }
        };
        look(&mut walk, usual);
        if !walk.has_more || plan.mode == Mode::Strict {
            return (usual, usual);
        }
        if !is_loose {
            (walk.style, walk.check) = (Style::Any, Check::Nothing);
            look(&mut walk, all);
            return (usual, all);
        }
        std::mem::swap(strict, usual);
        let how = (Style::Needed, Check::Possible);
        let mut walk = Walk::new(plan, ahead, failed, wrong, steps, how);
        look(&mut walk, usual);
        all.clone_from(usual);
        if walk.has_more {
            walk.style = Style::Any;
            look(&mut walk, all);
        }
        for ((usual, all), strict) in usual.iter_mut().zip(all.iter_mut()).zip(strict) {
            if !strict.is_wrong && strict.names == all.names {
                (*usual, *all) = (*strict, *strict);
            }
        }
        (usual, all)
    }

    /// The same for a list or an object if only the names count, whatever the values are. Also
    /// returns all names that any of the classes knows, in their order. Each of them is there as
    /// the place where its member ends. If it is only about what is different from one class to the
    /// next, then what is in a member that is the same for all of them is left out.
    pub fn names_for(
        &mut self,
        plan: &'p Plan,
        ahead: &mut dyn Ahead,
        place: (usize, bool),
        classes: &[Want],
        is_different: bool,
    ) -> (&[Known], &[usize]) {
        let Inside { below, wrong, names, steps, .. } = self;
        names.clear();
        let (failed, how) = (Failed::default(), (Style::Any, Check::Nothing));
        let mut walk = Walk::new(plan, ahead, &failed, wrong, steps, how);
        walk.names = Some(&mut *names);
        let known = below.look_at(&mut walk, place, classes, DEEPEST, is_different);
        names.sort_unstable();
        names.dedup();
        (known, names)
    }
}

/// One look at an object and at all that is inside of it.
struct Walk<'a, 'p> {
    plan: &'p Plan,
    ahead: &'a mut dyn Ahead,
    failed: &'a Failed,
    /// See `Inside::wrong`, and if there is something new in it.
    wrong: &'a mut Failed,
    is_new: bool,
    /// See `Inside::steps`.
    steps: &'a mut usize,
    /// There is something that takes any names.
    has_dicts: bool,
    style: Style,
    check: Check,
    /// There is something that only counts in another style, or if nothing is checked.
    has_more: bool,
    /// See `Inside::names_for`.
    names: Option<&'a mut Vec<usize>>,
}

impl<'a, 'p> Walk<'a, 'p> {
    fn new(
        plan: &'p Plan,
        ahead: &'a mut dyn Ahead,
        failed: &'a Failed,
        wrong: &'a mut Failed,
        steps: &'a mut usize,
        (style, check): (Style, Check),
    ) -> Self {
        let (is_new, has_dicts, has_more) = (false, false, false);
        let names = None;
        Walk { plan, ahead, failed, wrong, is_new, steps, has_dicts, style, check, has_more, names }
    }

    /// Is it already clear that the object at this place cannot be this?
    fn is_wrong(&self, start: usize, class: u32) -> bool {
        let has = |all: &Failed| !all.is_empty() && all.contains(&(start, class));
        self.check != Check::Nothing && (has(self.failed) || has(self.wrong))
    }
}

/// How to find out if a class can take an object at all. This only looks at it from the outside, so
/// the values can still be wrong.
#[derive(Clone, Copy, PartialEq)]
enum Check {
    /// Everything has to be as it should be.
    Exact,
    /// Values can also be written in another way.
    Possible,
    /// The names are all that counts.
    Nothing,
}

impl Check {
    /// Could this value be right for a member of the class? There is no member if it is for a dict,
    /// or if nobody knows the name.
    fn takes(self, class: &Class, member: Option<Want>, kind: u8, value: &[u8]) -> bool {
        let (rules, slot) = (&class.node.rules, member.map(Want::slot));
        let kinds = slot.map(|slot| rules.kinds.get(slot).copied().unwrap_or((u8::MAX, u8::MAX)));
        let (fit, possible) = kinds.unwrap_or(class.kinds);
        match self {
            Check::Nothing => true,
            Check::Possible => possible & kind != 0,
            Check::Exact => {
                let is_one = |texts: &Vec<String>| {
                    let value = without_escapes(value);
                    texts.iter().any(|text| text.as_bytes() == &*value)
                };
                let mut values = rules.values.iter();
                fit & kind != 0 && values.all(|(at, texts)| Some(*at) != slot || is_one(texts))
            }
        }
    }

    /// The members that have to be there, one bit for each.
    fn needed<'p>(self, class: &Class<'p>) -> &'p [u64] {
        match self {
            Check::Exact => &class.node.rules.needed,
            Check::Possible => &class.node.rules.at_least,
            Check::Nothing => &[],
        }
    }
}

/// A member that a class knows.
struct Member {
    slot: usize,
    /// Is this the right name for it?
    is_exact: bool,
    /// If it has several names, this is the place of this one.
    name: usize,
    /// Can the value be right?
    fits: bool,
    /// Which one of `Level::deep` it is.
    deep: Option<usize>,
    /// Where it ends.
    end: usize,
}

/// Something that an object can be for.
struct Class<'p> {
    number: u32,
    node: &'p Node,
    /// Nothing means that it takes all of them, like a dict.
    members: Option<&'p Names>,
    /// Does it keep members with other names?
    keeps_all: bool,
    /// Is it something like a dict whose values can be anything?
    takes_anything: bool,
    /// What these are, if anything knows names in there.
    other: Want,
    /// Which kinds of values it takes for members that have no name here: as they are, and those
    /// that something can be made of.
    kinds: (u8, u8),
    /// Can the object be for it, as far as that is clear?
    fits: bool,
    /// The member that the one we are at right now is for, where its name comes in the class, and if
    /// its value can be right.
    here: Option<Want>,
    name: usize,
    fits_here: bool,
    found: Vec<Member>,
    /// What it knows of the names, what is known inside of these members and of the others, and
    /// both.
    names: Known,
    inside: Known,
    known: Known,
}

impl<'p> Class<'p> {
    fn new(plan: &'p Plan, want: Want) -> Self {
        let node = plan.node(want);
        let object = &node.object;
        let members = object.members().filter(|_| object.knows_names());
        let other = object.values().or_else(|| object.parts()?.other);
        let kinds = object.values().map(|value| plan.node(value));
        let kinds = kinds.map(|value| (value.fits, value.kinds()));
        let other = other.filter(|other| plan.has_names(*other)).unwrap_or(Want::NOBODY);
        Class {
            number: want.node(),
            node,
            members,
            keeps_all: object.keeps_all(),
            takes_anything: members.is_none() && other.is_nobody(),
            other,
            kinds: kinds.unwrap_or((u8::MAX, u8::MAX)),
            fits: true,
            here: None,
            name: 0,
            fits_here: true,
            found: Vec::new(),
            names: Known::default(),
            inside: Known::default(),
            known: Known::default(),
        }
    }

    /// All names have been seen. There are so many of them, and these members have to be there.
    fn count(&mut self, count: usize, needed: &[u64]) {
        // A name in another style only counts if the right one is not there. If there are several
        // of the same kind, it is the last one, but the others also have to be of a kind that fits:
        // whoever chooses the class for this object looks at all of them. And if a member has
        // several names, it is the first one of these.
        let of_name = |member: &Member| (member.slot, member.is_exact, Reverse(member.name));
        self.found.sort_by_key(of_name);
        self.found.dedup_by(|next, last| {
            let is_same = next.slot == last.slot;
            if is_same {
                next.fits &= last.fits || of_name(next) != of_name(last);
                std::mem::swap(last, next);
            }
            is_same
        });
        self.fits &= self.found.iter().all(|member| member.fits);
        let is_needed = |slot: usize| {
            let bits = needed.get(slot / 64).copied().unwrap_or_default();
            bits >> (slot % 64) & 1 != 0
        };
        let there = self.found.iter().filter(|member| is_needed(member.slot)).count();
        self.fits &= there as u32 == count_of(needed);
        let (names, keeps_all) = (self.found.len() as u32, self.keeps_all || count == 0);
        let names = self.members.map(|members| Known::new(members, names, keeps_all));
        self.names = names.unwrap_or_default();
    }
}

/// A list or an object that is one of the members.
struct Deep {
    start: usize,
    is_object: bool,
    /// See `Level::look`.
    is_even: bool,
}

/// Everything that somebody can want at one place. For the next object of a list, it is there
/// already.
struct Level<'p> {
    wants: Vec<Want>,
    /// Which ones of them know any names. All others take whatever comes, or nothing.
    have_names: Vec<bool>,
    /// All classes that an object can be for, and which want has which ones of them, in the order
    /// of the wants. Many ways can lead to the same class. It is only there once, or there would be
    /// more and more of them the deeper it gets.
    classes: Vec<Class<'p>>,
    takers: Vec<Taker>,
    around: Vec<Around>,
    /// What each of these wants knows of the list or object that was looked at last.
    known: Vec<Known>,
    /// What is wanted of the value that we are at right now.
    here: Vec<Want>,
    /// The members with something in them, and what each of the classes wants of them. A member
    /// only counts once for a class.
    deep: Vec<Deep>,
    theirs: Vec<(Want, bool)>,
    below: Below<'p>,
}

impl<'p> Level<'p> {
    fn new(plan: &'p Plan, wants: &[Want]) -> Self {
        let mut classes = Vec::<Class>::new();
        let (mut takers, mut around) = (Vec::new(), Vec::new());
        for (at, &want) in wants.iter().enumerate() {
            plan.add_takers(at, want, &mut takers, &mut around);
        }
        takers.sort_by_key(|(_, want)| want.node());
        let place = |(taker, want): (Taker, Want)| {
            if classes.last().is_none_or(|last| last.number != want.node()) {
                classes.push(Class::new(plan, want));
            }
            Taker { class: classes.len() - 1, ..taker }
        };
        let mut takers: Vec<_> = takers.into_iter().map(place).collect();
        takers.sort_by_key(|taker| taker.at);
        let have_names = wants.iter().map(|&want| plan.has_names(want)).collect();
        let known = vec![Known::default(); wants.len()];
        Level {
            wants: wants.to_vec(),
            have_names,
            classes,
            takers,
            around,
            known,
            here: Vec::new(),
            deep: Vec::new(),
            theirs: Vec::new(),
            below: Below::default(),
        }
    }

    /// Looks at the list or object that starts here. If this `is_even`, all that counts is what is
    /// different from one want to the next. Otherwise, there are others above that this is not for.
    fn look(
        &mut self,
        walk: &mut Walk<'_, 'p>,
        (start, is_object): (usize, bool),
        depth: usize,
        is_even: bool,
    ) {
        let back = walk.ahead.go_into(start);
        *walk.steps += 4 + self.wants.len() + self.takers.len() + self.classes.len();
        self.known.fill(Known::default());
        let takes = |node: &Node| match walk.check {
            Check::Nothing => true,
            Check::Possible if is_object => !matches!(node.object, Object::Never),
            Check::Possible => !matches!(node.list, List::Never),
            Check::Exact => node.fits & if is_object { OBJECT } else { LIST } != 0,
        };
        for (known, want) in self.known.iter_mut().zip(&self.wants) {
            known.is_wrong = !want.is_nobody() && !takes(walk.plan.node(*want));
        }
        match is_object {
            true => self.look_at_members(walk, start, depth, is_even),
            false => self.look_at_items(walk, depth, is_even),
        }
        walk.ahead.go_back(back);
        // Something that takes whatever comes is as good as the best one of the others.
        let others = self.known.iter().zip(&self.have_names);
        let others = others.filter(|(_, has_names)| **has_names);
        let best = others.map(|(known, _)| *known).reduce(Known::or);
        let best = best.unwrap_or_default().vaguely();
        for (known, has_names) in self.known.iter_mut().zip(&self.have_names) {
            if !has_names && known.vague > 0 {
                *known = Known { is_wrong: known.is_wrong, ..best };
            }
        }
    }

    fn look_at_items(&mut self, walk: &mut Walk<'_, 'p>, depth: usize, is_even: bool) {
        let mut index = 0;
        while let Some(value) = walk.ahead.item() {
            *walk.steps += 1;
            if let Some(&first @ (b'{' | b'[')) = value.first() {
                let size = value.len();
                let place = (walk.ahead.place() - size, first == b'{');
                // With `repair=True`, a list can stand for the only value in it.
                let (plan, is_only) = (walk.plan, index == 0 && walk.ahead.is_last());
                let is_wanted = |list: Want| {
                    is_only || list.is_nobody() || !matches!(plan.node(list).list, List::Only(_))
                };
                // If only the names count, nobody knows if the list has to stand for it.
                let is_itself = |list: Want| {
                    is_only
                        && walk.check == Check::Nothing
                        && !list.is_nobody()
                        && matches!(plan.node(list).list, List::Never)
                };
                let item = |list: &Want| match is_wanted(*list) {
                    true if is_itself(*list) => *list,
                    true => plan.item_of(*list, index),
                    false => Want::NOBODY,
                };
                self.here.clear();
                self.here.extend(self.wants.iter().map(item));
                let more = self.below.look(walk, place, &self.here, depth, is_even);
                for (known, more) in self.known.iter_mut().zip(more) {
                    *known = known.and(*more);
                }
            }
            index += 1;
        }
        if index != 1 && walk.check != Check::Nothing {
            // Then it does not stand for the only value in it.
            for (known, want) in self.known.iter_mut().zip(&self.wants) {
                known.is_wrong |=
                    !want.is_nobody() && matches!(walk.plan.node(*want).list, List::Only(_));
            }
        }
    }

    fn look_at_members(
        &mut self,
        walk: &mut Walk<'_, 'p>,
        start: usize,
        depth: usize,
        is_even: bool,
    ) {
        let (mut count, check) = (0, walk.check);
        for class in &mut self.classes {
            (class.inside, class.fits) = (Known::default(), !walk.is_wrong(start, class.number));
        }
        for around in &mut self.around {
            (around.is_it, around.known) = (false, Known::default());
        }
        self.deep.clear();
        self.theirs.clear();
        while let Some((name, value)) = walk.ahead.member() {
            let (kind, size, first) = (kind_of(value), value.len(), value.first().copied());
            count += 1;
            *walk.steps += 1 + self.classes.len();
            for class in &mut self.classes {
                let member = class.members.and_then(|members| members.find(name));
                let member = member.filter(|want| !want.is_nobody());
                let node = class.node;
                class.here = member.filter(|want| {
                    !want.has(Want::LOOSE)
                        || walk.style.counts(node.needs(*want), &mut walk.has_more)
                });
                class.name = class.members.map_or(0, |members| members.place_of(name));
                class.fits_here = check.takes(class, class.here, kind, value);
                // Which members count is only clear in the end, see `Class::count`.
                class.fits &= class.fits_here || class.here.is_some();
            }
            let mut deep = None;
            if let Some(first @ (b'{' | b'[')) = first {
                let known = self.theirs.len();
                let wants = self.classes.iter();
                let wants =
                    wants.map(|class| (class.here.unwrap_or(class.other), class.here.is_none()));
                self.theirs.extend(wants);
                let is_only = count == 1 && !self.around.is_empty() && walk.ahead.is_last();
                if is_only {
                    // If a class knows the name of the member, then the object is for that class.
                    let is_known = |at: usize| {
                        let mut takers = self.takers.iter().filter(|taker| taker.at == at);
                        takers.any(|taker| self.classes[taker.class].here.is_some())
                    };
                    // If only the names count, nobody knows which dicts have failed already.
                    let has_dict = |at: usize| {
                        let mut dicts = self.takers.iter().filter(|it| it.at == at && it.is_other);
                        check != Check::Nothing && dicts.any(|taker| self.classes[taker.class].fits)
                    };
                    for around in &mut self.around {
                        around.is_it = around.bracket == first
                            && !is_known(around.at)
                            && (around.of_dict & kind == 0 || !has_dict(around.at))
                            && walk.style.counts(around.is_needed, &mut walk.has_more);
                        let want = if around.is_it { around.want } else { Want::NOBODY };
                        self.theirs.push((want, true));
                    }
                }
                if self.theirs[known..].iter().any(|(want, _)| walk.plan.has_names(*want)) {
                    // A name in another style does not count if the right one is there as well.
                    let is_right = |it: &Class| it.here.is_some_and(|it| !it.has(Want::LOOSE));
                    let is_even = is_even && self.classes.iter().all(is_right);
                    let (start, is_object) = (walk.ahead.place() - size, first == b'{');
                    deep = Some(self.deep.len());
                    self.deep.push(Deep { start, is_object, is_even });
                } else {
                    self.theirs.truncate(known);
                }
            }
            for class in &mut self.classes {
                if let Some(here) = class.here {
                    let (slot, is_exact) = (here.slot(), !here.has(Want::LOOSE));
                    let (name, fits, end) = (class.name, class.fits_here, walk.ahead.place());
                    class.found.push(Member { slot, is_exact, name, fits, deep, end });
                }
            }
        }
        let size = self.classes.len();
        for (i, class) in self.classes.iter_mut().enumerate() {
            class.count(count, check.needed(class));
            if let Some(names) = &mut walk.names {
                names.extend(class.found.iter().map(|member| member.end));
            }
            for at in class.found.drain(..).filter_map(|member| member.deep) {
                self.theirs[at * size + i].1 = true;
            }
        }
        // Now it is clear which classes the object could be for, and only what these know counts.
        for (at, deep) in self.deep.iter().enumerate() {
            let last = if self.deep.len() == 1 { self.theirs.len() } else { (at + 1) * size };
            let theirs = &self.theirs[at * size..last];
            let mut fine = theirs.iter().zip(&self.classes).filter(|(_, class)| class.fits);
            let first = fine.next().map(|((want, _), _)| want.node());
            if deep.is_even && fine.all(|((want, _), _)| Some(want.node()) == first) {
                // It is the same for all of them.
                continue;
            }
            let fits = |i: usize| self.classes.get(i).is_none_or(|class| class.fits);
            let (plan, is_item) = (walk.plan, deep.is_object && check == Check::Nothing);
            let one = |(i, &(want, counts)): (usize, &(Want, bool))| match counts && fits(i) {
                true if is_item => plan.as_item(want),
                true => want,
                false => Want::NOBODY,
            };
            self.here.clear();
            self.here.extend(theirs.iter().enumerate().map(one));
            let place = (deep.start, deep.is_object);
            let inside = self.below.look(walk, place, &self.here, depth, deep.is_even);
            for (class, known) in self.classes.iter_mut().zip(inside) {
                class.inside = class.inside.and(*known);
            }
            for (around, known) in self.around.iter_mut().zip(inside.iter().skip(size)) {
                around.known = *known;
            }
        }
        for class in &mut self.classes {
            walk.has_dicts |= class.members.is_none();
            if class.fits && class.inside.is_wrong {
                class.fits = false;
                walk.is_new |= walk.wrong.insert((start, class.number));
            }
            walk.has_more |= !class.fits && check == Check::Exact;
        }
        // A dict takes any names, so it is as good as the best class. If its values can be
        // anything, then this goes for all that is inside of them as well.
        let best = |all: &mut dyn Iterator<Item = Known>| {
            let best = all.reduce(Known::or).unwrap_or_default();
            if count > 0 { best.vaguely() } else { best }
        };
        let is_fine = |class: &&Class| class.fits && class.members.is_some();
        let names = best(&mut self.classes.iter().filter(is_fine).map(|class| class.names));
        for class in &mut self.classes {
            let names = if class.members.is_some() { class.names } else { names };
            class.known = Known { is_wrong: !class.fits, ..names.and(class.inside) };
        }
        // It is as good as what the others would really take the object for.
        let of_each = || self.takers.chunk_by(|one, next| one.at == next.at);
        let rest = |takers| chosen(takers, &self.classes, count == 0, false);
        let whole = best(&mut of_each().filter_map(rest));
        for class in self.classes.iter_mut().filter(|class| class.takes_anything) {
            class.known = Known { is_wrong: !class.fits, ..whole };
        }
        for takers in self.takers.chunk_by(|one, next| one.at == next.at) {
            let known = chosen(takers, &self.classes, count == 0, true);
            self.known[takers[0].at] = known.unwrap_or_default();
        }
        // The name of what is only there for its value gets lost. That only counts if somebody wants a
        // dict here, because then it could be one of the names in it.
        let is_dict = |class: &Class| class.members.is_none() && !class.takes_anything;
        let is_name = self.classes.iter().any(|class| class.fits && is_dict(class));
        for around in self.around.iter().filter(|around| around.is_it && !around.known.is_wrong) {
            // If nothing is known in there either, then it is no better, but it can be the only
            // way.
            let known = &mut self.known[around.at];
            if around.known.names > 0 || known.is_wrong {
                *known = Known { lost: around.known.lost + is_name as u32, ..around.known };
            }
        }
    }
}

/// What is known of an object by the one of these that it is for. The dict of a union is only for
/// objects that do not fit, or that the best class knows nothing of. If not all of them count, then
/// those that take anything are left out, and those that cannot take the object.
fn chosen(takers: &[Taker], classes: &[Class], is_empty: bool, is_all: bool) -> Option<Known> {
    let best = |is_other: bool| {
        let takers = takers.iter().filter(|taker| taker.is_other == is_other);
        let classes = takers.map(|taker| &classes[taker.class]);
        let classes = classes.filter(|class| is_all || class.fits && !class.takes_anything);
        classes.map(|class| class.known).reduce(Known::or)
    };
    let (class, dict) = (best(false), best(true));
    let is_it = |known: &Known| !known.is_wrong && (known.names > 0 || is_empty);
    class.filter(is_it).or_else(|| class.into_iter().chain(dict).reduce(Known::or))
}

/// The levels below one, or those for objects where nobody knows yet which class they are for.
#[derive(Default)]
struct Below<'p>(Vec<Level<'p>>);

impl<'p> Below<'p> {
    /// So many of them are kept, one for each member with a list or an object in it.
    const MOST: usize = 16;

    /// What somebody knows of the list or object at this place, for each of the wants. For
    /// `is_even`, see `Level::look`.
    fn look(
        &mut self,
        walk: &mut Walk<'_, 'p>,
        place: (usize, bool),
        wants: &[Want],
        depth: usize,
        is_even: bool,
    ) -> &[Known] {
        // Nobody needs to know it if it is the same for all of them, or if nobody knows any names.
        let is_same = is_even && wants.windows(2).all(|pair| pair[0].node() == pair[1].node());
        if depth == 0 || is_same || !wants.iter().any(|want| walk.plan.has_names(*want)) {
            return &[];
        }
        self.look_at(walk, place, wants, depth - 1, is_even)
    }

    fn look_at(
        &mut self,
        walk: &mut Walk<'_, 'p>,
        place: (usize, bool),
        wants: &[Want],
        depth: usize,
        is_even: bool,
    ) -> &[Known] {
        let nodes = || wants.iter().map(|want| want.node());
        let is_it = |level: &Level| level.wants.iter().map(|want| want.node()).eq(nodes());
        let at = self.0.iter().position(is_it).unwrap_or_else(|| {
            if self.0.len() == Below::MOST {
                self.0.clear();
            }
            self.0.push(Level::new(walk.plan, wants));
            self.0.len() - 1
        });
        let level = &mut self.0[at];
        level.look(walk, place, depth, is_even);
        &level.known
    }
}
