//! Learning how objects are laid out.
//!
//! The objects of a list are mostly built alike: the same members in the same
//! order, with the same white space between them. So once the way from one
//! wanted value to the next has been searched, it is written down: stretches of
//! text that should come again, and values in between that may change. Following
//! a known way means comparing and hopping, which is a lot faster than searching.
//!
//! A layout never changes a result. The same bytes always lead to the same
//! place, and if anything differs from what is known, the search takes over.

use crate::read::keys::Keys;
use crate::read::skip::Seen;

/// This much text is compared at once.
pub(crate) const CHUNK: usize = 32;

/// No step.
pub(crate) const NONE: u32 = u32::MAX;

/// Enough for a few ways through an object with 64 members.
const MOST_STEPS: usize = 400;
/// Longer stretches of text are not worth it: something like a value that has
/// always been the same is hardly ever that long.
const MOST_CHUNKS: usize = 64;
/// How many texts are tried at one place before the search takes over.
const MOST_OTHERS: usize = 12;
/// Values are compared for this many members.
const MOST_VALUES: usize = 256;

/// What comes after the text of a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Then {
    /// A value to note and to hop over.
    Value,
    /// A wanted value that its own type has to read.
    Pause,
    /// Nothing: the object has ended.
    End,
    /// Nothing of interest, up to the end of the object.
    Leave,
}

/// A stretch of text that should come next, and what comes after it.
#[derive(Clone, Copy)]
#[repr(C, align(64))]
pub(crate) struct Step {
    /// The last 32 bytes of the text or less.
    pub text: [u8; CHUNK],
    /// The members that have been found after this step.
    pub found: u64,
    /// One bit for each byte of `text` that is not used.
    pub spare: u32,
    /// The step after this one.
    pub next: u32,
    /// The step to try instead if the text is another one.
    pub other: u32,
    /// Where the text before `text` is kept, and how many chunks that is.
    pub more: u32,
    pub chunks: u8,
    /// How many bytes of `text` are used.
    pub len: u8,
    pub then: Then,
    /// Where to note the place of the value.
    pub slot: u8,
    /// The length that the value has always had so far, or `Step::VARIES`.
    pub length: u8,
    /// Above zero as long as it pays off to look for large values among those
    /// that were here before.
    pub luck: u8,
}

impl Step {
    /// The value does not always have the same length. This is a length, too,
    /// but there are so few values with it that expecting it does no harm.
    pub const VARIES: u8 = 31;

    /// Holds a place until something is known about it. No text matches this.
    const EMPTY: Step = Step {
        text: [0xFF; CHUNK],
        found: 0,
        spare: 0,
        next: NONE,
        other: NONE,
        more: 0,
        chunks: 0,
        len: 0,
        then: Then::End,
        slot: 0,
        length: Step::VARIES,
        luck: Seen::LUCK,
    };
}

/// A stretch of text and what comes after it, as it was found.
#[derive(Clone, Copy)]
pub(crate) struct Leg<'t> {
    pub text: &'t [u8],
    pub then: Then,
    pub slot: u8,
    /// How long the value is, unless it is nested.
    pub length: Option<usize>,
    pub found: u64,
}

/// A member in between that nobody asked for, and its value if it has always been the same.
type Between = (Box<[u8]>, Option<Box<[u8]>>);

/// All that is known about the objects of one type.
pub struct Layout {
    /// The address of the names that this is about.
    keys: usize,
    /// The first step belongs to the start of the object.
    pub(crate) steps: Vec<Step>,
    /// The first parts of longer texts.
    pub(crate) more: Vec<[u8; CHUNK]>,
    /// Where to go on, for each set of members that have been found.
    entries: Vec<(u64, u32)>,
    values: Vec<Between>,
    objects: usize,
    lessons: usize,
    /// Some text had no room any more.
    full: bool,
    /// How often the search had to help out, and how many objects there had been
    /// when this was last looked at.
    misses: usize,
    checked: usize,
    patience: usize,
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            keys: 0,
            steps: Vec::new(),
            more: Vec::new(),
            entries: Vec::new(),
            values: Vec::new(),
            objects: 0,
            lessons: 0,
            full: false,
            misses: 0,
            checked: 0,
            patience: 256,
        }
    }
}

impl Layout {
    /// Notes that another object starts, and makes sure that what is known is
    /// about these names.
    #[inline(always)]
    pub(crate) fn start(&mut self, keys: &'static Keys) {
        let keys = std::ptr::from_ref(keys).cast::<()>().addr();
        if self.keys != keys {
            *self = Layout { keys, ..Layout::default() };
        }
        self.objects += 1;
    }

    /// Something new came up. Is it worth the time to write it down? One object
    /// alone is not, and there is nothing to learn if they are all different.
    pub(crate) fn wants_lesson(&mut self) -> bool {
        self.misses += 1;
        if self.misses > self.patience {
            if self.full && self.misses > (self.objects - self.checked) / 4 {
                // What is known does not help any more. Start over, but do not
                // do that all the time.
                let patience = self.patience.saturating_mul(2);
                *self = Layout { keys: self.keys, objects: 2, patience, ..Layout::default() };
            }
            (self.misses, self.checked) = (0, self.objects);
        }
        self.objects >= 2 && self.lessons < 64 + self.objects / 4 && !self.full
    }

    /// Will the value of this member be another one next time?
    pub(crate) fn changes(&mut self, key: &[u8], value: &[u8]) -> bool {
        if let Some((_, known)) = self.values.iter_mut().find(|(name, _)| **name == *key) {
            if known.as_deref() != Some(value) {
                *known = None;
            }
            return known.is_none();
        }
        if self.values.len() == MOST_VALUES || key.len() > MOST_CHUNKS * CHUNK {
            return true;
        }
        // Some kinds of values tend to stay the same. As long as they do, they
        // are part of the text to compare, and there is no need to stop.
        let stays = match value {
            b"null" | b"false" | b"true" => true,
            [b'{' | b'[', ..] => value.len() <= 160,
            _ => false,
        };
        self.values.push((key.into(), stays.then(|| value.into())));
        !stays
    }

    /// The first step after these members have been found, or `NONE`.
    pub(crate) fn entry(&mut self, found: u64, all: u64) -> u32 {
        if let Some(&(_, step)) = self.entries.iter().find(|entry| entry.0 == found) {
            return step;
        }
        if self.full {
            return NONE;
        }
        if self.steps.is_empty() && found != 0 {
            self.entry(0, all);
        }
        let step = self.push();
        self.entries.push((found, step));
        if found == all {
            // Nothing is needed any more.
            let leave = &mut self.steps[step as usize];
            *leave = Step { spare: u32::MAX, found, then: Then::Leave, ..Step::EMPTY };
        }
        step
    }

    fn push(&mut self) -> u32 {
        self.steps.push(Step::EMPTY);
        self.full |= self.steps.len() >= MOST_STEPS;
        self.steps.len() as u32 - 1
    }

    /// Writes down a way that starts at step `at`.
    pub(crate) fn learn(&mut self, mut at: u32, legs: &[Leg], all: u64) {
        self.lessons += 1;
        if legs.iter().any(|leg| leg.text.is_empty() || leg.text.len() > MOST_CHUNKS * CHUNK) {
            return;
        }
        for (i, leg) in legs.iter().enumerate() {
            // Is this one known already? Otherwise it goes to the end of the
            // list of those that can come here.
            let mut others = 0;
            while !self.is_known(at, leg) {
                match self.steps[at as usize].other {
                    NONE => break,
                    other => at = other,
                }
                others += 1;
                if others == MOST_OTHERS {
                    self.full = true;
                    return;
                }
            }
            if !self.is_known(at, leg) {
                if self.steps[at as usize].text != Step::EMPTY.text {
                    let new = self.push();
                    self.steps[at as usize].other = new;
                    at = new;
                }
                let next = match leg.then {
                    Then::End => NONE,
                    _ if i + 1 < legs.len() => self.push(),
                    _ => self.entry(leg.found, all),
                };
                self.steps[at as usize] = self.step(leg, next);
            }
            at = self.steps[at as usize].next;
        }
    }

    /// Turns a leg into a step.
    fn step(&mut self, leg: &Leg, next: u32) -> Step {
        // All chunks but the last one are full.
        let chunks = (leg.text.len() - 1) / CHUNK;
        let (first, last) = leg.text.split_at(chunks * CHUNK);
        let mut step = Step {
            text: [0; CHUNK],
            found: leg.found,
            spare: (u32::MAX as u64).wrapping_shl(last.len() as u32) as u32,
            next,
            more: self.more.len() as u32,
            chunks: chunks as u8,
            len: last.len() as u8,
            then: leg.then,
            slot: leg.slot,
            ..Step::EMPTY
        };
        step.text[..last.len()].copy_from_slice(last);
        // Not for empty strings: numbers cannot be that short.
        if let Some(length @ 1..32) = leg.length {
            step.length = length as u8;
        }
        self.more.extend_from_slice(first.as_chunks().0);
        step
    }

    /// Is this what step `at` is about?
    fn is_known(&self, at: u32, leg: &Leg) -> bool {
        let step = &self.steps[at as usize];
        let (first, last) = leg.text.split_at((leg.text.len() - 1) / CHUNK * CHUNK);
        let more = &self.more[step.more as usize..][..step.chunks as usize];
        (step.then, step.slot) == (leg.then, leg.slot)
            && step.text[..step.len as usize] == *last
            && more == first.as_chunks().0
    }
}

impl std::fmt::Debug for Layout {
    /// One line for each step, for the speed lab.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "{} objects, {} lessons, {} steps",
            self.objects,
            self.lessons,
            self.steps.len()
        )?;
        for (i, step) in self.steps.iter().enumerate() {
            let mut text = self.more[step.more as usize..][..step.chunks as usize].concat();
            text.extend_from_slice(&step.text[..step.len as usize]);
            let text = String::from_utf8_lossy(&text).replace('\n', "~");
            let link = |to: u32| if to == NONE { -1 } else { to as i64 };
            let (next, other) = (link(step.next), link(step.other));
            writeln!(
                f,
                "{i:4}: {:?} {} next {next} other {other} length {} luck {} {text:?}",
                step.then, step.slot, step.length, step.luck
            )?;
        }
        Ok(())
    }
}
