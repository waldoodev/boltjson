//! Finding out what the objects at some place look like, and writing it down.

use super::Open;
use crate::read::layout::{CHUNK, NONE};
use crate::read::open::maker::Maker;
use crate::read::open::memory::{
    Known, LONG, LOOKS, MOST_MEMBERS, MOST_STEPS, Owner, Shape, Step, hash, inside,
};
use crate::read::reader::after_colon;
use crate::simd::Simd;

impl<S: Simd, M: Maker> Open<'_, '_, S, M> {
    /// Is it worth the time to write down what an object like this looks like?
    #[inline(always)]
    pub(super) fn wants_lesson(
        &mut self,
        spot: u32,
        order: u32,
        count: usize,
        want: M::Want,
    ) -> bool {
        let spot = &mut self.memory.spots[spot as usize];
        if spot.want != want {
            // Some object inside of this one has needed the place for something else.
            return false;
        }
        spot.objects += 1;
        // This one alone is not, and there is nothing to learn if they are all different.
        let is_known = spot.recent.contains(&order);
        let place = spot.objects as usize % spot.recent.len();
        spot.recent[place] = order;
        let wants = is_known
            && spot.lessons < 8 + spot.objects / 8
            && (1..=MOST_MEMBERS).contains(&count)
            && self.memory.steps.len() <= MOST_STEPS;
        spot.lessons += wants as u32;
        wants
    }

    /// Writes down what the object between these places looks like. Gives up if there is
    /// something unusual in it.
    #[cold]
    #[inline(never)]
    pub(super) fn learn(
        &mut self,
        spot: u32,
        start: usize,
        end: usize,
        want: M::Want,
    ) -> Option<()> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.learn_here(spot, start, end, want),
        )
    }

    #[inline(always)]
    fn learn_here(&mut self, spot: u32, start: usize, end: usize, want: M::Want) -> Option<()> {
        let text = self.reader.text();
        let (mut names, mut legs, mut same) = (Vec::new(), Vec::new(), Vec::new());
        let (mut from, mut nested) = (start, 0);
        self.reader.go_to(start);
        loop {
            self.reader.space();
            if self.reader.takes(b'}') {
                break;
            }
            if !names.is_empty() {
                self.reader.expect(b',').ok()?;
                self.reader.space();
            }
            let at = self.reader.position() + 1;
            let name = self.reader.place(at - 1)?;
            if name.has_escapes() {
                return None;
            }
            let raw = text.get(at..at + name.length()?)?;
            let value = after_colon(text, name.after())?;
            let place = self.reader.place(value)?;
            let after = place.after();
            let want = self.maker.member(want, raw).ok()?;
            if self.maker.depends(want) {
                // Another object can start in the same way and have other members after that.
                return None;
            }
            let stays = place.length().is_some_and(|length| length <= LONG);
            same.push((stays && self.maker.stays(want)).then(|| text[value..after].into()));
            legs.push(text[from..value].to_vec());
            let name = self.maker.name(raw, true, want).ok()?;
            let hash = hash(raw);
            let inside = inside(spot, raw.first().copied().unwrap_or(0), hash, nested);
            nested += place.length().is_none() as usize;
            names.push(Known { name, hash, inside, want });
            from = after;
            self.reader.go_to(after);
        }
        legs.push(text[from..end].to_vec());
        if legs.iter().any(|leg| leg.len() > LONG) {
            return None;
        }
        // How much of it is like the shapes that are known here?
        let (mut like, mut most) = (NONE, 0);
        for other in self.memory.shapes_at(spot) {
            let known = &self.memory.shapes[other as usize];
            let steps = known.plain..known.plain + known.nodes.len() as u32;
            let same = steps.zip(&legs).take_while(|(at, leg)| self.memory.text(*at) == **leg);
            let count = same.count();
            if count > most {
                (like, most) = (other, count);
            }
        }
        if most == legs.len() {
            return None;
        }
        let known = self.memory.shapes.get(like as usize).map(|known| known.nodes.clone());
        let nodes = (0..legs.len()).map(|i| match &known {
            _ if i == 0 => 0,
            Some(known) if i <= most => known[i],
            _ => {
                self.memory.nodes += 1;
                self.memory.nodes
            }
        });
        let shape = Shape {
            nodes: nodes.collect(),
            names: names.into(),
            same,
            model: None,
            plain: NONE,
            first: NONE,
            other: NONE,
            looks: LOOKS,
            uses: 0,
            misses: 0,
        };
        self.memory.add_shape(spot, &legs, shape);
        Some(())
    }

    /// Finds out which values stay the same.
    #[cold]
    #[inline(never)]
    pub(super) fn review(
        &mut self,
        shape: u32,
        spot: u32,
        start: usize,
        object: &M::Object,
        want: M::Want,
    ) -> Option<()> {
        self.reader.simd().vectorize(
            #[inline(always)]
            || self.review_here(shape, spot, start, object, want),
        )
    }

    #[inline(always)]
    fn review_here(
        &mut self,
        shape: u32,
        spot: u32,
        start: usize,
        object: &M::Object,
        want: M::Want,
    ) -> Option<()> {
        if self.memory.spots[spot as usize].shape != shape {
            // This is an older version, or there was another shape at this place meanwhile.
            return None;
        }
        let known = &mut self.memory.shapes[shape as usize];
        if known.looks == 0 {
            known.misses += 1;
            if known.misses < 4 + known.uses / 16 {
                return None;
            }
        }
        // Compare all values with what they have been so far.
        let end = self.reader.position();
        let mut pos = start;
        let mut same = known.same.clone();
        for (i, same) in same.iter_mut().enumerate() {
            let step = &self.memory.steps[known.plain as usize + i];
            pos += step.chunks as usize * CHUNK + step.len as usize;
            let after = self.reader.place(pos)?.after();
            if same.as_deref() != self.reader.bytes(pos, after) {
                *same = None;
            }
            pos = after;
        }
        self.reader.go_to(end);
        if known.looks > 1 {
            // Nothing has been left out of any object yet, so this can change.
            (known.looks, known.same) = (known.looks - 1, same);
        } else if self.memory.steps.len() <= MOST_STEPS {
            (known.looks, known.misses) = (0, 0);
            self.settle(shape, spot, same, object, want).ok()?;
        }
        Some(())
    }

    /// Makes a better version of a shape, one that knows which values stay the same.
    ///
    /// The old version stays as it is, because there can be an object that has been read
    /// halfway with it.
    fn settle(
        &mut self,
        shape: u32,
        spot: u32,
        mut same: Vec<Option<Box<[u8]>>>,
        object: &M::Object,
        want: M::Want,
    ) -> Result<(), M::Error> {
        let memory = &mut *self.memory;
        let known = &memory.shapes[shape as usize];
        let (names, nodes, other) = (known.names.clone(), known.nodes.clone(), known.other);
        let count = names.len();
        let legs: Vec<_> = (0..=count).map(|i| memory.text(known.plain + i as u32)).collect();
        // The texts up to values that change, and the first member of each.
        let (mut texts, mut text, mut first) = (Vec::new(), Vec::new(), 0);
        for (i, leg) in legs.iter().enumerate() {
            text.extend_from_slice(leg);
            // There has to be room for this value and the next text.
            if text.len() > u8::MAX as usize * CHUNK - 2 * LONG && i < count {
                same[i] = None;
            }
            if let Some(Some(same)) = same.get(i) {
                text.extend_from_slice(same);
                continue;
            }
            texts.push((std::mem::take(&mut text), first, i));
            first = i + 1;
        }
        let stays = same.iter().flatten().count() > 0;
        let (mut model, mut change) = (self.maker.object(want)?, Vec::new());
        for (Known { name, want, .. }, same) in names.iter().zip(&same) {
            if !self.maker.uses(*want) {
                continue;
            }
            if same.is_none() {
                change.push((name, *want));
            }
            let value = same.as_ref().and_then(|_| self.maker.get(object, name, *want));
            let value = value.unwrap_or_else(|| self.maker.nothing());
            self.maker.set(&mut model, name, value, *want)?;
        }
        let model = Some(self.maker.model(model, &change, want));

        // The new version takes the place of the old one.
        let id = memory.shapes.len() as u32;
        let shape = Shape {
            names,
            nodes,
            same,
            model,
            plain: NONE,
            first: NONE,
            other: NONE,
            looks: 0,
            uses: 0,
            misses: 0,
        };
        memory.add_shape(spot, &legs, shape);
        memory.shapes[id as usize].other = other;
        if stays {
            let plain = memory.shapes[id as usize].plain;
            let start = memory.steps.len() as u32;
            for (k, (text, first, slot)) in texts.iter().enumerate() {
                let member = memory.steps[plain as usize + slot];
                let at = start + k as u32;
                let next = if member.ends { id } else { at + 1 };
                // If it is about one member only, there is no use in trying it again.
                let again = if first == slot { at } else { plain + *first as u32 };
                memory.add_step(text, Owner { plain: again, shape: id }, Step { next, ..member });
                memory.steps[plain as usize + slot].next = next;
            }
            memory.shapes[id as usize].first = start;
            memory.spots[spot as usize].step = start;
        }
        Ok(())
    }
}
