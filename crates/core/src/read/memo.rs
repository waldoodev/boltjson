//! Remembering from one document to the next what documents look like.
//!
//! Programs read the same kinds of documents over and over. What was learned
//! about a type stays with the thread, so the next document is fast from its
//! first byte on. This only ever makes a difference in speed: see `layout`.

use std::any::{Any, TypeId, type_name};
use std::cell::RefCell;

/// What is known about one type.
struct Entry {
    id: TypeId,
    name: &'static str,
    /// Not there while it is in use.
    memo: Option<Box<dyn Any>>,
}

/// A memo that is made once it is needed. Without this, there would be no end to
/// the memos of types that contain themselves.
#[derive(Default)]
pub struct Later(Option<Box<dyn Any>>);

impl Later {
    /// Calls `f` with the memo, which must be of the same type every time.
    #[inline(always)]
    pub(crate) fn with<M: Default + 'static, R>(&mut self, f: impl FnOnce(&mut M) -> R) -> R {
        if size_of::<M>() == 0 {
            return f(&mut M::default());
        }
        let memo = self.0.get_or_insert_with(|| Box::new(M::default()));
        f(memo.downcast_mut().expect("it was made for this type"))
    }
}

thread_local! {
    static ENTRIES: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
}

/// The memo of one type, taken out of the table for as long as it is needed.
pub(crate) struct Taken<M> {
    memo: Box<M>,
    /// Where it belongs.
    at: usize,
}

/// Takes the memo that belongs to type `T`. If it is in use, because someone reads JSON while
/// reading JSON, or if there are no thread locals any more, this one learns anew.
#[inline(always)]
pub(crate) fn take<T, M: Default + 'static>() -> Taken<M> {
    // Two types can have memos of the same type, so the name helps to tell
    // them apart. Mixing them up would cost time but never change a result.
    let (id, name) = (TypeId::of::<M>(), type_name::<T>());
    let known = ENTRIES.try_with(|entries| {
        let mut entries = entries.try_borrow_mut().ok()?;
        let is_it = |entry: &Entry| entry.id == id && std::ptr::eq(entry.name, name);
        let at = entries.iter().position(is_it)?;
        let memo = entries[at].memo.take()?.downcast().ok()?;
        Some(Taken { memo, at })
    });
    known.ok().flatten().unwrap_or_else(|| first(id, name))
}

/// Makes a memo, and a place for it if there is none.
#[cold]
#[inline(never)]
fn first<M: Default + 'static>(id: TypeId, name: &'static str) -> Taken<M> {
    let place = ENTRIES.try_with(|entries| {
        let mut entries = entries.try_borrow_mut().ok()?;
        let is_it = |entry: &Entry| entry.id == id && std::ptr::eq(entry.name, name);
        entries.iter().position(is_it).or_else(|| {
            entries.push(Entry { id, name, memo: None });
            Some(entries.len() - 1)
        })
    });
    Taken { memo: Box::default(), at: place.ok().flatten().unwrap_or(usize::MAX) }
}

impl<M: 'static> Taken<M> {
    #[inline(always)]
    pub(crate) fn memo(&mut self) -> &mut M {
        &mut self.memo
    }

    /// Puts the memo back. Without this, it is forgotten.
    #[inline(always)]
    pub(crate) fn put_back(self) {
        let _ = ENTRIES.try_with(|entries| {
            if let Ok(mut entries) = entries.try_borrow_mut()
                && let Some(entry) = entries.get_mut(self.at)
                && entry.id == TypeId::of::<M>()
            {
                entry.memo = Some(self.memo);
            }
        });
    }
}

/// Forgets everything that was learned on this thread.
pub fn forget() {
    let _ = ENTRIES.try_with(|entries| {
        if let Ok(mut entries) = entries.try_borrow_mut() {
            entries.clear();
        }
    });
}
