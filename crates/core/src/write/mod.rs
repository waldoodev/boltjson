//! Writing JSON.
//!
//! Between two values there is always the same text: the quote that ends a
//! string, a comma, the next name, a colon. All of this is put together at
//! compile time, so what is left to do between two values is one single copy.

mod digits;
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
mod eights;
mod escapes;
mod floats;
mod lists;
pub(crate) mod open;
mod rows;
pub(crate) mod short;
pub(crate) mod strings;
mod types;
mod wholes;
pub(crate) mod wide;

use std::cell::RefCell;
use std::convert::Infallible;
use std::hint::cold_path;

use fearless_simd::Level;

use crate::read::LARGE;
use crate::simd::{Simd, level, with_simd};
use crate::write::rows::Work;
use crate::write::strings::part;

/// Text that is known at compile time, laid out to be copied in whole chunks.
#[derive(Clone, Copy)]
pub struct Gap {
    chunks: [[u8; Gap::CHUNK]; Gap::MOST],
    len: usize,
}

impl Gap {
    pub(crate) const CHUNK: usize = 32;
    const MOST: usize = 4;
    pub const NONE: Gap = Gap { chunks: [[0; Gap::CHUNK]; Gap::MOST], len: 0 };

    pub const fn new(text: &str) -> Gap {
        let text = text.as_bytes();
        let mut gap = Gap::NONE;
        while gap.len < text.len() {
            gap = gap.with(text[gap.len]);
        }
        gap
    }

    pub const fn join(parts: &[&Gap]) -> Gap {
        let mut gap = Gap::NONE;
        let mut i = 0;
        while i < parts.len() {
            let mut k = 0;
            while k < parts[i].len {
                gap = gap.with(parts[i].chunks[k / Gap::CHUNK][k % Gap::CHUNK]);
                k += 1;
            }
            i += 1;
        }
        gap
    }

    const fn with(mut self, byte: u8) -> Gap {
        assert!(self.len < Gap::CHUNK * Gap::MOST, "this member name is too long");
        self.chunks[self.len / Gap::CHUNK][self.len % Gap::CHUNK] = byte;
        self.len += 1;
        self
    }

    pub(crate) const fn len(&self) -> usize {
        self.len
    }

    const fn byte(&self, i: usize) -> u8 {
        self.chunks[i / Gap::CHUNK][i % Gap::CHUNK]
    }

    /// Leaves out the first byte.
    const fn without_first(&self) -> Gap {
        let (mut gap, mut i) = (Gap::NONE, 1);
        while i < self.len {
            gap = gap.with(self.byte(i));
            i += 1;
        }
        gap
    }

    /// Leaves out the last byte.
    const fn without_last(&self) -> Gap {
        Gap { chunks: self.chunks, len: self.len.saturating_sub(1) }
    }

    /// Which chunk is the last one.
    const fn last(&self) -> usize {
        self.len.saturating_sub(1) / Gap::CHUNK
    }

    /// Writes the last chunk of the text to the front of a window, along with
    /// some bytes after it that do not matter. Returns where to go on. Most texts
    /// have just this one chunk.
    #[inline(always)]
    pub(crate) fn put_end(&self, room: &mut Window) -> usize {
        let chunk = &self.chunks[self.last()];
        let len = self.len - self.last() * Gap::CHUNK;
        // Small stores are less likely to end up in two cache lines.
        if len <= 16 {
            room[..16].copy_from_slice(&chunk[..16]);
        } else {
            room[..Gap::CHUNK].copy_from_slice(chunk);
        }
        len
    }

    /// Writes all chunks before the last one.
    #[inline(always)]
    pub(crate) fn put_start<O: Out>(&self, out: &mut O, mut at: usize) -> Result<usize, O::Full> {
        for chunk in &self.chunks[..self.last()] {
            out.window(&mut at)?[..Gap::CHUNK].copy_from_slice(chunk);
            at += Gap::CHUNK;
        }
        Ok(at)
    }

    /// Writes the text and returns where to go on.
    #[inline(always)]
    pub fn put<O: Out>(&self, out: &mut O, at: usize) -> Result<usize, O::Full> {
        let mut at = self.put_start(out, at)?;
        let len = self.put_end(out.window(&mut at)?);
        Ok(at + len)
    }

    /// The same for a text that can be empty.
    #[inline(always)]
    pub fn put_any<O: Out>(&self, out: &mut O, at: usize) -> Result<usize, O::Full> {
        if self.len == 0 { Ok(at) } else { self.put(out, at) }
    }

    /// Writes only the first `len` bytes.
    #[inline(always)]
    pub(crate) fn put_part<O: Out>(
        &self,
        len: usize,
        out: &mut O,
        mut at: usize,
    ) -> Result<usize, O::Full> {
        for (i, chunk) in self.chunks[..len.div_ceil(Gap::CHUNK)].iter().enumerate() {
            out.window(&mut at)?[..Gap::CHUNK].copy_from_slice(chunk);
            at += Gap::CHUNK.min(len - i * Gap::CHUNK);
        }
        Ok(at)
    }
}

/// What comes before a value of a certain type, with the start of the value if there
/// is enough room for that as well.
pub struct Lead {
    pub gap: Gap,
    /// The start of the value is in there.
    whole: bool,
}

impl Lead {
    pub const fn new<T: ToJson + ?Sized>(parts: &[&Gap]) -> Lead {
        let gap = Gap::join(parts);
        let whole = gap.len + T::START.len <= Gap::CHUNK * Gap::MOST;
        Lead { gap: if whole { Gap::join(&[&gap, &T::START]) } else { gap }, whole }
    }

    /// Writes all of it and then a value up to its end, which is a part of `C`.
    #[inline(always)]
    pub fn write<C: ToJson + ?Sized, S: Simd, T: ToJson + ?Sized, O: Out>(
        &self,
        simd: S,
        value: &T,
        out: &mut O,
        at: usize,
    ) -> Result<usize, O::Full> {
        self.write_first::<C, _, _, _>(simd, value, &self.gap, out, at)
    }

    /// The same with something more before it.
    #[inline(always)]
    pub fn write_first<C: ToJson + ?Sized, S: Simd, T: ToJson + ?Sized, O: Out>(
        &self,
        simd: S,
        value: &T,
        before: &Gap,
        out: &mut O,
        at: usize,
    ) -> Result<usize, O::Full> {
        if self.whole {
            return write_part::<C, _, _, _>(simd, value, before, out, at);
        }
        let at = before.put(out, at)?;
        write_part::<C, _, _, _>(simd, value, const { &T::START }, out, at)
    }
}

/// The name of a variant, laid out to be copied in one step.
pub struct Word {
    text: [u8; 32],
    len: usize,
}

impl Word {
    /// There is room for up to 32 bytes.
    pub const fn new(text: &str) -> Word {
        let text = text.as_bytes();
        let mut word = Word { text: [0; 32], len: text.len() };
        let mut i = 0;
        while i < text.len() {
            word.text[i] = text[i];
            i += 1;
        }
        word
    }

    #[inline(always)]
    pub fn put<O: Out>(&self, before: &Gap, out: &mut O, at: usize) -> Result<usize, O::Full> {
        let mut at = before.put_start(out, at)?;
        let room = out.window(&mut at)?;
        let start = before.put_end(room);
        *part(room, start) = self.text;
        Ok(at + start + self.len)
    }
}

/// Writes a comma if there is `some` value before it.
#[inline(always)]
pub fn put_comma<O: Out>(some: bool, out: &mut O, mut at: usize) -> Result<usize, O::Full> {
    out.window(&mut at)?[0] = b',';
    Ok(at + some as usize)
}

/// Writes the members of a value into an object that has some already.
#[inline(always)]
pub fn write_inside<S: Simd, T: ToJson + ?Sized, O: Out>(
    simd: S,
    value: &T,
    out: &mut O,
    at: usize,
) -> Result<usize, O::Full> {
    const { assert!(T::OBJECT, "the content of a variant with a tag has to be an object") };
    // If only a bracket is the same every time, there can be no members at all.
    if const { T::START.len < 2 } {
        return copy_inside(value, out, at);
    }
    let before = const { &Gap::join(&[&Gap::new(","), &T::START.without_first()]) };
    let at = write_part::<T, _, _, _>(simd, value, before, out, at)?;
    const { &T::END.without_last() }.put_any(out, at)
}

#[cold]
#[inline(never)]
fn copy_inside<T: ToJson + ?Sized, O: Out>(
    value: &T,
    out: &mut O,
    mut at: usize,
) -> Result<usize, O::Full> {
    let text = to_vec(value);
    let members = &text[1..text.len() - 1];
    if members.is_empty() {
        return Ok(at);
    }
    at = const { &Gap::new(",") }.put(out, at)?;
    for part in members.chunks(LONG) {
        out.long_window(&mut at, part.len())?[..part.len()].copy_from_slice(part);
        at += part.len();
    }
    Ok(at)
}

/// Room for a chunk of what comes before a value and then for the value, or for a
/// part of it. This is much more than most of them need, but if it is always the
/// same, there is little to check.
pub type Window = [u8; WINDOW];
const WINDOW: usize = 448;

/// Where new text goes. The writers keep track of the place on their own, because
/// the compiler then has it in a register all the time.
pub trait Out {
    /// What there is to say if it is full.
    type Full;

    /// Room from `at` on. This can also move `at` to another place.
    fn window(&mut self, at: &mut usize) -> Result<&mut Window, Self::Full>;

    /// All the room that there is at the moment.
    fn all(&mut self) -> &mut [u8];

    /// The same with room for a text of any length up to `LONG`. There can be up to
    /// 64 bytes more in it.
    #[inline(always)]
    fn long_window(&mut self, at: &mut usize, len: usize) -> Result<&mut [u8], Self::Full> {
        Ok(self.window_and_work(at, len)?.0)
    }

    /// The same, and memory that lists of numbers need.
    fn window_and_work(
        &mut self,
        at: &mut usize,
        len: usize,
    ) -> Result<(&mut [u8], &mut Work), Self::Full>;
}

/// How much text has room in one piece in any case.
pub(crate) const LONG: usize = 4096;

/// How much the processor always moves between its caches at once. Writing is
/// faster if the output starts where such a line does.
const LINE: usize = 64;

/// A type that can be written as JSON.
pub trait ToJson {
    /// What all values of this type start with: a quote, a bracket, a name.
    const START: Gap = Gap::NONE;
    /// What all values of this type end with.
    const END: Gap = Gap::NONE;
    /// Strings, numbers and the like.
    const PLAIN: bool = false;
    /// All values of this type are objects.
    const OBJECT: bool = false;
    /// How many plain values are in one of this type, about. If there are many, it
    /// is better to have the code for them in one place only.
    const SIZE: usize = 1;

    /// Writes `before`, which ends with the start of the value, and then the value
    /// up to its end. All of that goes into `out` from `at` on. Returns where to go
    /// on.
    fn write_json<S: Simd, O: Out>(
        &self,
        simd: S,
        before: &Gap,
        out: &mut O,
        at: usize,
    ) -> Result<usize, O::Full>;

    /// Writes all values of a list that has some, without the brackets, if there is
    /// a faster way than one by one.
    #[doc(hidden)]
    #[inline(always)]
    fn write_many<S: Simd, O: Out>(
        _simd: S,
        _items: &[Self],
        _out: &mut O,
        _at: usize,
    ) -> Option<Result<usize, O::Full>>
    where
        Self: Sized,
    {
        None
    }

    /// The same for a list of lists with `N` values each.
    #[doc(hidden)]
    #[inline(always)]
    fn write_rows<const N: usize, S: Simd, O: Out>(
        _simd: S,
        _rows: &[[Self; N]],
        _out: &mut O,
        _at: usize,
    ) -> Option<Result<usize, O::Full>>
    where
        Self: Sized,
    {
        None
    }
}

/// A type that the names of members can be made of, for maps.
pub trait ToKey {
    /// Writes `before`, which ends with a quote, and then the name without one.
    fn write_key<S: Simd, O: Out>(
        &self,
        simd: S,
        before: &Gap,
        out: &mut O,
        at: usize,
    ) -> Result<usize, O::Full>;
}

/// Writes a value that is a part of the type `C`.
#[inline(always)]
pub fn write_part<C: ToJson + ?Sized, S: Simd, T: ToJson + ?Sized, O: Out>(
    simd: S,
    value: &T,
    before: &Gap,
    out: &mut O,
    at: usize,
) -> Result<usize, O::Full> {
    if const { S::SMALL || C::SIZE > LARGE || T::SIZE > LARGE } {
        return write_apart(simd, value, before, out, at);
    }
    value.write_json(simd, before, out, at)
}

/// The same in a function of its own.
#[inline(never)]
fn write_apart<S: Simd, T: ToJson + ?Sized, O: Out>(
    simd: S,
    value: &T,
    before: &Gap,
    out: &mut O,
    at: usize,
) -> Result<usize, O::Full> {
    simd.vectorize(
        #[inline(always)]
        || value.write_json(simd, before, out, at),
    )
}

/// Writes a value from the start of `out` on, and returns where it ends.
#[inline(always)]
fn write_all<T: ToJson + ?Sized, O: Out>(
    level: Level,
    value: &T,
    out: &mut O,
) -> Result<usize, O::Full> {
    #[inline(always)]
    fn run<S: Simd, T: ToJson + ?Sized, O: Out>(
        simd: S,
        value: &T,
        out: &mut O,
    ) -> Result<usize, O::Full> {
        let at = value.write_json(simd, const { &T::START }, out, 0)?;
        const { &T::END }.put(out, at)
    }
    with_simd!(level, simd => run(simd, value, out))
}

/// Text goes right to where it stays. This is the fastest way, but there has to be
/// enough room for all of it from the start.
struct Direct<'a> {
    room: &'a mut [u8],
    work: &'a mut Work,
}

/// There was not enough room.
struct Full;

impl Out for Direct<'_> {
    type Full = Full;

    #[inline(always)]
    fn window(&mut self, at: &mut usize) -> Result<&mut Window, Full> {
        // This subtraction is the same every time, so the compiler does it once and
        // is left with one comparison. It also sees that no other check is needed.
        let last = self.room.len().checked_sub(WINDOW).ok_or(Full)?;
        if *at > last {
            return Err(Full);
        }
        // Returning an error here as well would be the same, but then the compiler
        // merges both checks before it sees that the second one cannot fail.
        Ok(self.room[*at..].first_chunk_mut().expect("this is large enough"))
    }

    #[inline(always)]
    fn all(&mut self) -> &mut [u8] {
        self.room
    }

    #[inline(always)]
    fn window_and_work(
        &mut self,
        at: &mut usize,
        len: usize,
    ) -> Result<(&mut [u8], &mut Work), Full> {
        let window = self.room.get_mut(*at..*at + len + LINE).ok_or(Full)?;
        Ok((window, self.work))
    }
}

/// Writes a value to the front of `bytes` and returns how long it is, or `None` if
/// there is not enough room.
///
/// The caller tries this until it works. If all of this was a part of its loop, the compiler
/// would do lots of work up front that few values need: it does not change from one attempt to
/// the next.
#[inline(never)]
pub(crate) fn write_into<T: ToJson + ?Sized>(
    level: Level,
    value: &T,
    bytes: &mut [u8],
    work: &mut Work,
) -> Option<usize> {
    write_all(level, value, &mut Direct { room: bytes, work }).ok()
}

/// Memory where text is put together before it moves on to the end of the output.
///
/// This is for new output, whose memory could not be written to directly without
/// filling it with something first. As this is a small piece, it always stays in
/// the fastest cache, so writing into it is quick.
pub struct Stage {
    room: Room,
    work: Work,
}

#[repr(align(64))]
struct Room([u8; Stage::SIZE]);

impl Stage {
    /// Large enough for `memcpy` to use the instruction that was made for copies
    /// like these. Many single stores in a row would hold up the reads after them.
    const SIZE: usize = 8 * 1024;

    pub const fn new() -> Self {
        Stage { room: Room([0; Stage::SIZE]), work: Work::NONE }
    }
}

impl Default for Stage {
    fn default() -> Self {
        Stage::new()
    }
}

/// Where long text goes.
pub trait Sink {
    /// Adds the next piece.
    fn add(&mut self, text: &[u8]);
}

/// Text goes to the stage, and each time that is full, all of it moves on.
struct Staged<'a, K> {
    stage: &'a mut Stage,
    sink: &'a mut K,
}

impl<K: Sink> Staged<'_, K> {
    /// Moves all whole lines on and returns where to go on.
    #[cold]
    #[inline(never)]
    fn move_on(&mut self, at: usize) -> usize {
        let end = at - at % LINE;
        self.sink.add(&self.stage.room.0[..end]);
        // There is nothing left if the last window was filled up to its last byte.
        self.stage.room.0.copy_within(end..Stage::SIZE.min(end + LINE), 0);
        at % LINE
    }
}

impl<K: Sink> Out for Staged<'_, K> {
    type Full = Infallible;

    #[inline(always)]
    fn window(&mut self, at: &mut usize) -> Result<&mut Window, Infallible> {
        if *at > Stage::SIZE - WINDOW {
            cold_path();
            *at = self.move_on(*at);
        }
        Ok(self.stage.room.0[*at..].first_chunk_mut().expect("this is large enough"))
    }

    #[inline(always)]
    fn all(&mut self) -> &mut [u8] {
        &mut self.stage.room.0
    }

    #[inline(always)]
    fn window_and_work(
        &mut self,
        at: &mut usize,
        len: usize,
    ) -> Result<(&mut [u8], &mut Work), Infallible> {
        if *at + len + LINE > Stage::SIZE {
            cold_path();
            *at = self.move_on(*at);
        }
        Ok((&mut self.stage.room.0[*at..][..len + LINE], &mut self.stage.work))
    }
}

/// Output that grows with the text.
struct Growing {
    done: Vec<u8>,
    /// How long the last long output was.
    expected: usize,
}

impl Sink for Growing {
    fn add(&mut self, text: &[u8]) {
        if self.done.capacity() == 0 {
            self.done.reserve_exact(self.expected.max(4 * Stage::SIZE));
        }
        self.done.extend_from_slice(text);
    }
}

/// What a thread needs to write values into new memory.
struct Desk {
    stage: Stage,
    output: Growing,
}

impl Desk {
    const fn new() -> Self {
        Desk { stage: Stage::new(), output: Growing { done: Vec::new(), expected: 0 } }
    }

    fn write<T: ToJson + ?Sized>(&mut self, level: Level, value: &T) -> Vec<u8> {
        let Desk { stage, output } = self;
        // Something can be left from a value that panicked.
        output.done = Vec::new();
        let Ok(end) = write_all(level, value, &mut Staged { stage, sink: output });
        let mut done = std::mem::take(&mut output.done);
        let is_long = !done.is_empty();
        done.extend_from_slice(&stage.room.0[..end]);
        if is_long {
            output.expected = done.len();
            if done.capacity() / 2 > done.len() {
                done.shrink_to_fit();
            }
        }
        done
    }
}

thread_local! {
    static DESK: RefCell<Desk> = const { RefCell::new(Desk::new()) };
}

/// Writes a value as JSON.
///
/// If there are many of them, a [`Buffer`] is faster.
pub fn to_vec<T: ToJson + ?Sized>(value: &T) -> Vec<u8> {
    to_vec_with(level(), value)
}

/// Writes a value as JSON. This takes a little longer than [`to_vec`].
pub fn to_string<T: ToJson + ?Sized>(value: &T) -> String {
    // It always is UTF-8, but without unsafe code there is no way to tell that to the compiler.
    String::from_utf8(to_vec(value)).expect("everything that is written is UTF-8")
}

pub(crate) fn to_vec_with<T: ToJson + ?Sized>(level: Level, value: &T) -> Vec<u8> {
    let written = DESK.try_with(|desk| Some(desk.try_borrow_mut().ok()?.write(level, value)));
    match written {
        Ok(Some(bytes)) => bytes,
        // It is in use already, or the thread is about to end.
        _ => Desk::new().write(level, value),
    }
}

/// Room for output that is used again and again. This is faster than getting new
/// memory for every value.
#[derive(Default)]
pub struct Buffer {
    /// Everything in here has been written to at some time, so it can be handed
    /// out without filling it first.
    bytes: Vec<u8>,
    work: Work,
}

impl Buffer {
    pub const fn new() -> Self {
        Buffer { bytes: Vec::new(), work: Work::NONE }
    }

    /// Writes a value as JSON.
    pub fn write<T: ToJson + ?Sized>(&mut self, value: &T) -> &[u8] {
        self.write_with(level(), value)
    }

    pub(crate) fn write_with<T: ToJson + ?Sized>(&mut self, level: Level, value: &T) -> &[u8] {
        loop {
            let start = self.bytes.as_ptr().align_offset(LINE).min(self.bytes.len());
            let room = &mut self.bytes[start..];
            if let Some(len) = write_into(level, value, room, &mut self.work) {
                return &self.bytes[start..][..len];
            }
            self.grow();
        }
    }

    /// Makes more room. What has been written so far is written again: this
    /// happens a few times only, for the first documents.
    #[cold]
    #[inline(never)]
    fn grow(&mut self) {
        let size = (self.bytes.len() * 4).max(1024);
        // The old bytes are of no use, so do not copy them.
        self.bytes = Vec::new();
        self.bytes = vec![0; size];
    }
}
