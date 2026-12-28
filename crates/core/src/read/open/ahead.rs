//! Looking at an object before it is read.

use crate::read::escapes::resolve;
use crate::read::open::maker::Ahead;
use crate::read::reader::{Reader, TAIL, after_colon};
use crate::simd::Simd;

/// Looking ahead is only quick if it is not done over and over again for the same text.
///
/// If many objects are inside of each other and each of them has to be looked at first, then the
/// innermost ones would be stepped over each time. So once it was too much, it is written down
/// where all lists and objects end.
#[derive(Default)]
pub(super) struct Looks {
    /// So many bytes have been stepped over.
    bytes: usize,
    /// Where each list and object starts and ends, in the order of the text.
    pub(super) ends: Vec<(usize, usize)>,
    /// So many bytes have been read in vain, because an object was not what it seemed to be.
    vain: usize,
}

impl Looks {
    /// This is too much, as a multiple of the document.
    const MOST: usize = 8;
    /// The same for what was read in vain. To get there, it takes many objects inside of each other
    /// that all are something else than they seem to be.
    const MOST_VAIN: usize = 64;

    /// The end of the value that starts at this place, if it is a list or an object, and if this is
    /// known.
    fn end(&self, start: usize) -> Option<usize> {
        let at = self.ends.binary_search_by_key(&start, |&(start, _)| start).ok()?;
        Some(self.ends[at].1)
    }

    /// So much of an object was read in vain. Is there time to read it as something else?
    pub(super) fn has_time(&mut self, text: &[u8], count: usize) -> bool {
        self.vain += count;
        self.vain / Looks::MOST_VAIN <= text.len() + TAIL
    }

    /// Another list or object was stepped over.
    pub(super) fn note(&mut self, text: &[u8], count: usize) {
        self.bytes += count;
        if self.bytes / Looks::MOST > text.len() && self.ends.is_empty() {
            self.write_down(text);
        }
    }

    #[cold]
    #[inline(never)]
    fn write_down(&mut self, text: &[u8]) {
        let (mut open, mut at) = (Vec::new(), 0);
        while let Some(byte) = text.get(at) {
            match byte {
                b'"' => {
                    at += 1;
                    while text.get(at).is_some_and(|&byte| byte != b'"') {
                        at += 1 + (text[at] == b'\\') as usize;
                    }
                }
                b'[' | b'{' => {
                    open.push(self.ends.len());
                    self.ends.push((at, 0));
                }
                b']' | b'}' => match open.pop() {
                    Some(start) => self.ends[start].1 = at + 1,
                    None => break,
                },
                _ => {}
            }
            at += 1;
        }
        // Those that do not end are not in here.
        self.ends.retain(|&(_, end)| end != 0);
    }
}

/// Looks at an object without reading it.
pub(super) struct LookAhead<'r, 'a, S: Simd> {
    pub(super) reader: &'r mut Reader<'a, S>,
    pub(super) looks: &'r mut Looks,
    /// For names with escapes.
    pub(super) scratch: &'r mut Vec<u8>,
    /// Where it starts, and where it goes on.
    pub(super) start: usize,
    pub(super) at: usize,
}

impl<S: Simd> LookAhead<'_, '_, S> {
    /// Where the next member or item starts, or the end of all of them.
    #[inline(always)]
    fn next(&mut self) -> Option<usize> {
        self.reader.go_to(self.at);
        self.reader.space();
        if self.at != self.start + 1 {
            self.reader.expect(b',').ok()?;
            self.reader.space();
        }
        Some(self.reader.position())
    }

    /// Steps over a value.
    #[inline(always)]
    fn step_over(&mut self, value: usize) -> Option<&[u8]> {
        let text = self.reader.text();
        let is_open = matches!(text.get(value), Some(b'{' | b'['));
        self.at = match if is_open { self.looks.end(value) } else { None } {
            Some(end) => end,
            None => self.reader.place(value)?.after(),
        };
        if is_open {
            self.looks.note(text, self.at - value);
        }
        text.get(value..self.at)
    }

    #[inline(always)]
    fn member_here(&mut self) -> Option<(&[u8], &[u8])> {
        let (text, start) = (self.reader.text(), self.next()?);
        if text.get(start) != Some(&b'"') {
            return None;
        }
        let name = self.reader.place(start)?;
        let value = after_colon(text, name.after())?;
        self.step_over(value)?;
        let value = text.get(value..self.at)?;
        if name.has_escapes() {
            let resolved = resolve(self.reader.simd(), text, start + 1, self.scratch).ok()?;
            return Some((&self.scratch[..resolved.len], value));
        }
        Some((text.get(start + 1..name.after() - 1)?, value))
    }

    #[inline(always)]
    fn item_here(&mut self) -> Option<&[u8]> {
        let (text, start) = (self.reader.text(), self.next()?);
        if matches!(text.get(start), None | Some(b']')) {
            return None;
        }
        self.step_over(start)
    }
}

impl<S: Simd> Ahead for LookAhead<'_, '_, S> {
    fn member(&mut self) -> Option<(&[u8], &[u8])> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.member_here(),
        )
    }

    fn item(&mut self) -> Option<&[u8]> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.item_here(),
        )
    }

    fn go_into(&mut self, start: usize) -> (usize, usize) {
        (std::mem::replace(&mut self.start, start), std::mem::replace(&mut self.at, start + 1))
    }

    fn go_back(&mut self, (start, at): (usize, usize)) {
        (self.start, self.at) = (start, at);
    }

    fn place(&self) -> usize {
        self.at
    }

    fn is_last(&self) -> bool {
        let rest = self.reader.text().get(self.at..).unwrap_or_default();
        let next = rest.iter().find(|byte| !matches!(byte, b' ' | b'\n' | b'\r' | b'\t'));
        next != Some(&b',')
    }

    fn size(&self) -> usize {
        self.reader.text().len()
    }
}

/// Finds out if a text starts with a number, or with a list of a few numbers. Returns how many
/// there are in that list or 0, and whether these are whole numbers.
pub(super) fn look_ahead(text: &[u8]) -> Option<(usize, bool)> {
    let is_row = text.first() == Some(&b'[');
    let (mut numbers, mut fractions, mut is_fraction) = (0, 0, false);
    for &byte in text[is_row as usize..].iter().take(200) {
        match byte {
            b'0'..=b'9' | b'-' | b'+' | b' ' | b'\n' | b'\r' | b'\t' => {}
            b'.' | b'e' | b'E' => is_fraction = true,
            b',' | b']' => {
                numbers += 1;
                fractions += is_fraction as usize;
                is_fraction = false;
                if byte == b']' || !is_row {
                    let is_usual = fractions == 0 || fractions == numbers;
                    return is_usual.then_some((if is_row { numbers } else { 0 }, fractions == 0));
                }
            }
            _ => return None,
        }
    }
    None
}
