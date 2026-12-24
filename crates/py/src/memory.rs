//! Memory that stays from one call to the next, and what to do if there is no more of it.

use std::any::Any;
use std::cell::Cell;
use std::panic::{self, AssertUnwindSafe, PanicHookInfo};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::thread::LocalKey;

use peek::HAS_LOCK;
use pyo3::buffer::{Element, PyBuffer};
use pyo3::exceptions::PyMemoryError;
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;

type Place<M> = Mutex<Option<Box<M>>>;

/// More than one of them is needed if there are several threads, or if a function of the user
/// that is called from here calls this library again.
const PLACES: usize = if HAS_LOCK { 8 } else { 64 };
pub(crate) type Memories<M> = [Place<M>; PLACES];

pub(crate) const fn memories<M>() -> Memories<M> {
    [const { Mutex::new(None) }; PLACES]
}

/// Which one of them a thread takes first. Mostly there is only one thread at a time, and what the
/// others have learned helps it as well. But if they really run at the same time, each of them has
/// its own one, so that nobody is in the way of anybody else.
#[inline(always)]
fn first() -> usize {
    if HAS_LOCK { 0 } else { FIRST.with(|&first| first) }
}

static THREADS: AtomicUsize = AtomicUsize::new(0);
thread_local! {
    static FIRST: usize = THREADS.fetch_add(1, Ordering::Relaxed) % PLACES;
}

/// The memory that a thread has for itself. To take one that everybody can have, a lock is needed,
/// and for a small document that takes a good part of the time. So a thread that comes back again
/// and again gets to keep what it has used.
///
/// It is never freed: when a thread ends, it is too late to do anything with Python's objects.
/// That is fine, because only a few threads get one, and only once.
pub(crate) struct Own<M: 'static>(Cell<State<M>>);

enum State<M: 'static> {
    /// It gets one after so many calls.
    After(u32),
    /// There is none, or a call is using it.
    Away,
    Here(&'static mut M),
}

impl<M> Own<M> {
    pub(crate) const fn new() -> Self {
        // Some programs start a new thread for each request. Those have to share.
        Own(Cell::new(State::After(1000)))
    }
}

/// How many threads have asked for one.
static OWNERS: AtomicUsize = AtomicUsize::new(0);

/// Does some work with the first memory that is not in use. This never waits for anything.
///
/// Returns `None` if there are too many calls inside of each other already. Each one of them
/// takes some room on the stack, so this could be the end of the whole program otherwise.
#[inline(always)]
pub(crate) fn with_memory<M, T>(
    own: &'static LocalKey<Own<M>>,
    memories: &Memories<M>,
    new: impl Fn() -> M,
    work: impl FnOnce(&mut M) -> T,
) -> Option<T> {
    own.with(
        #[inline(always)]
        |own| match own.0.replace(State::Away) {
            State::Here(memory) => {
                let result = work(memory);
                own.0.set(State::Here(memory));
                Some(result)
            }
            State::After(calls) => with_shared(own, calls, memories, new, work),
            State::Away => with_shared(own, 0, memories, new, work),
        },
    )
}

/// The same with a memory that all threads can have. After so many `calls`, this one gets its own,
/// but never if that is 0.
#[inline(never)]
fn with_shared<M, T>(
    own: &Own<M>,
    calls: u32,
    memories: &Memories<M>,
    new: impl Fn() -> M,
    work: impl FnOnce(&mut M) -> T,
) -> Option<T> {
    let (before, after) = memories.split_at(first());
    let mut place = after.first().and_then(take);
    let mut nested = None;
    if place.is_none() {
        nested = Some(Nested::new()?);
        place = after.iter().skip(1).chain(before).find_map(take);
    }
    // If all of them are in use, there is a new one just for this.
    let mut other = None;
    let memory = place.as_deref_mut().unwrap_or(&mut other);
    let result = work(memory.get_or_insert_with(|| boxed(new)));
    if calls > 1 {
        own.0.set(State::After(calls - 1));
    } else if calls == 1 && OWNERS.fetch_add(1, Ordering::Relaxed) < PLACES {
        let memory = memory.take();
        own.0.set(memory.map_or(State::Away, |memory| State::Here(Box::leak(memory))));
    }
    drop(nested);
    Some(result)
}

fn take<M>(place: &Place<M>) -> Option<MutexGuard<'_, Option<Box<M>>>> {
    match place.try_lock() {
        Ok(memory) => Some(memory),
        Err(TryLockError::WouldBlock) => None,
        Err(TryLockError::Poisoned(poisoned)) => {
            // Something went very wrong here, so do not trust what is in there.
            place.clear_poison();
            let mut memory = poisoned.into_inner();
            *memory = None;
            Some(memory)
        }
    }
}

/// This must not be on the stack of the function above, which can be there many times.
#[cold]
#[inline(never)]
fn boxed<M>(new: impl Fn() -> M) -> Box<M> {
    Box::new(new())
}

/// Counts the calls in this thread that did not get the first memory.
struct Nested;

thread_local! {
    /// How many there are, and where on the stack the first one of them is.
    static NESTED: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

impl Nested {
    const MOST: usize = 128;

    /// Together, they can take so many bytes of the stack. Most systems have a megabyte or more.
    const STACK: usize = 512 << 10;

    #[cold]
    #[inline(never)]
    fn new() -> Option<Self> {
        let here = 0_u8;
        let here = std::ptr::from_ref(&here).addr();
        let (count, first) = NESTED.get();
        let first = if count == 0 { here } else { first };
        if count == Self::MOST || first.abs_diff(here) > Self::STACK {
            return None;
        }
        NESTED.set((count + 1, first));
        Some(Nested)
    }
}

impl Drop for Nested {
    fn drop(&mut self) {
        let (count, first) = NESTED.get();
        NESTED.set((count - 1, first));
    }
}

#[cold]
pub(crate) fn no_memory() -> PyErr {
    PyMemoryError::new_err(())
}

/// An empty Vec that so many things fit into, if there is enough memory.
pub(crate) fn room_for<T>(count: usize) -> PyResult<Vec<T>> {
    let mut all = Vec::new();
    all.try_reserve_exact(count).map_err(|_| no_memory())?;
    Ok(all)
}

/// Copies everything that some other object has in its memory, if there is enough of it here.
pub(crate) fn copy_of<T: Element + Default>(
    buffer: &PyBuffer<T>,
    py: Python<'_>,
) -> PyResult<Vec<T>> {
    let mut copy = room_for(buffer.item_count())?;
    copy.resize(buffer.item_count(), T::default());
    buffer.copy_to_slice(py, &mut copy)?;
    Ok(copy)
}

/// Puts all of them into a Vec, if there is enough memory.
#[inline(always)]
pub(crate) fn collect<T>(mut items: impl Iterator<Item = T>) -> PyResult<Vec<T>> {
    let mut all = room_for(items.size_hint().0)?;
    while let Some(item) = items.next() {
        if all.len() == all.capacity() {
            all.try_reserve(1 + items.size_hint().0).map_err(|_| no_memory())?;
        }
        all.push(item);
    }
    Ok(all)
}

/// Switches Python's garbage collector off when there are many new lists and dicts, until this
/// is dropped.
///
/// After some hundred of them, it goes through all young objects to find those that nobody needs
/// any more. While a document is being read, there are none.
pub(crate) struct Pause<'py> {
    py: Python<'py>,
    /// How many lists and dicts there are so far.
    count: u32,
    enable: Option<&'static Py<PyAny>>,
}

/// `isenabled`, `disable` and `enable` of Python's module `gc`. If threads really run at the same
/// time, others could change it meanwhile, so there are no pauses then.
static COLLECTOR: PyOnceLock<Option<[Py<PyAny>; 3]>> = PyOnceLock::new();

impl<'py> Pause<'py> {
    /// So many lists and dicts can be there before it is worth the effort.
    const FEW: u32 = 256;

    pub fn new(py: Python<'py>) -> Self {
        Pause { py, count: 0, enable: None }
    }

    /// The collector stays on.
    pub fn never(py: Python<'py>) -> Self {
        Pause { count: Self::FEW, ..Pause::new(py) }
    }

    /// Has to be called for each new list or dict.
    #[inline(always)]
    pub fn count(&mut self) {
        self.count = self.count.wrapping_add(1);
        if self.count == Self::FEW {
            // If this does not work, it only takes longer.
            self.enable = self.start().unwrap_or(None);
        }
    }

    /// The same for something that is made of four objects.
    #[inline(always)]
    pub fn count_four(&mut self) {
        // It does not have to be exact, but it must not miss the end.
        if self.count < Self::FEW - 4 {
            self.count += 3;
        }
        self.count();
    }

    #[cold]
    #[inline(never)]
    fn start(&self) -> PyResult<Option<&'static Py<PyAny>>> {
        let py = self.py;
        let functions = COLLECTOR.get_or_try_init(py, || {
            let is_locked = match py.import("sys")?.getattr_opt("_is_gil_enabled")? {
                Some(is_locked) => is_locked.call0()?.is_truthy()?,
                None => true,
            };
            if !is_locked {
                return PyResult::Ok(None);
            }
            let collector = py.import("gc")?;
            let function = |name| PyResult::Ok(collector.getattr(name)?.unbind());
            Ok(Some([function("isenabled")?, function("disable")?, function("enable")?]))
        })?;
        let Some([is_enabled, disable, enable]) = functions else { return Ok(None) };
        if !is_enabled.bind(py).call0()?.is_truthy()? {
            return Ok(None);
        }
        disable.bind(py).call0()?;
        Ok(Some(enable))
    }
}

impl Drop for Pause<'_> {
    #[inline(always)]
    fn drop(&mut self) {
        if let Some(enable) = self.enable {
            // This is only one flag, so nothing can go wrong.
            let _ = enable.bind(self.py).call0();
        }
    }
}

/// PyO3 panics if Python has no memory for a new object. This is the message then.
const NO_OBJECT: &str = "PyObject pointer is null";

/// A panic needs some memory itself. If there is none, this is what it gets.
static RESERVE: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn fill_reserve() {
    if let Ok(mut reserve) = RESERVE.try_lock() {
        // If there is not even enough for this, then it has to work without it.
        let _ = reserve.try_reserve_exact(256 * 1024);
    }
}

fn is_about_memory(payload: &(dyn Any + Send)) -> bool {
    payload.downcast_ref::<&str>() == Some(&NO_OBJECT)
}

/// Makes panics that are only about missing memory silent, and lets them have some.
pub(crate) fn prepare() {
    fill_reserve();
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |info: &PanicHookInfo<'_>| {
        if !is_about_memory(info.payload()) {
            return usual(info);
        }
        if let Ok(mut reserve) = RESERVE.try_lock() {
            *reserve = Vec::new();
        }
    }));
}

/// Does some work that makes objects. If Python has no memory for something, this returns the
/// same error as Python itself.
#[inline(always)]
pub(crate) fn guarded<T>(work: impl FnOnce() -> PyResult<T>) -> PyResult<T> {
    // An error is large, so it takes another way out than an object.
    let mut failure = None;
    let work = || match work() {
        Ok(object) => Some(object),
        Err(error) => {
            failure = Some(error);
            None
        }
    };
    // What the work has changed cannot be used any more after a panic, because its lock is
    // poisoned.
    match panic::catch_unwind(AssertUnwindSafe(work)) {
        Ok(Some(object)) => Ok(object),
        Ok(None) => Err(failure.unwrap_or_else(no_memory)),
        Err(payload) => Err(after_panic(payload)),
    }
}

#[cold]
#[inline(never)]
fn after_panic(payload: Box<dyn Any + Send>) -> PyErr {
    if !is_about_memory(&*payload) {
        panic::resume_unwind(payload);
    }
    drop(payload);
    fill_reserve();
    no_memory()
}
