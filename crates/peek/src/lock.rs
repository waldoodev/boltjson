//! Keeps other threads away from an object while it is being read.
//!
//! With the global lock, there is nothing to do, because no other thread can run anyway. Without it,
//! each object has a small lock of its own, and Python only changes a list or a dict while it holds
//! that one. So whoever has it can read them in peace.

#[cfg(Py_GIL_DISABLED)]
pub(crate) use each::{Lock, Section, are_known};
#[cfg(not(Py_GIL_DISABLED))]
pub(crate) use global::{Lock, Section};

#[cfg(not(Py_GIL_DISABLED))]
mod global {
    use pyo3::prelude::*;

    use crate::Row;

    pub(crate) struct Lock;

    pub(crate) struct Section;

    impl Section {
        #[inline(always)]
        pub fn new() -> Self {
            Section
        }
    }

    impl Lock {
        #[inline(always)]
        pub fn new<T>(_: &Bound<'_, T>, _: &mut Section) -> Self {
            Lock
        }

        #[inline(always)]
        pub fn of_row(_: Row<'_, '_>, _: &mut Section) -> Self {
            Lock
        }
    }
}

#[cfg(Py_GIL_DISABLED)]
mod each {
    use std::mem::MaybeUninit;
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicU8, Ordering};

    use pyo3::ffi;
    use pyo3::prelude::*;
    use pyo3::types::PyList;

    use crate::Row;
    use crate::objects::Seen;

    /// The first bit of a lock says if somebody has it, and the second one if others are waiting.
    /// This is the same in each extension that was made for this version of Python, because the
    /// functions for it are a part of them.
    const FREE: u8 = 0;
    const TAKEN: u8 = 1;

    /// If somebody else has a lock, Python's own functions wait for it, and they need this place
    /// until it is given back.
    pub(crate) struct Section(MaybeUninit<ffi::PyCriticalSection>);

    impl Section {
        #[inline(always)]
        pub fn new() -> Self {
            Section(MaybeUninit::uninit())
        }
    }

    /// No other thread can change the object as long as this is there.
    ///
    /// Meanwhile, nothing must be done that could wait for something or run any Python code: the one
    /// that it waits for could need this object. So only looking at objects is fine, taking new
    /// references to them, and `Lock::now`.
    ///
    /// Above all, no reference must be dropped, even if it is not the last one. The object can belong
    /// to another thread, and then Python puts it into the queue of that one. For that, it needs
    /// another lock, and sometimes it even empties the queue right away. This runs the code of
    /// objects that have nothing to do with the document.
    pub(crate) struct Lock<'a> {
        object: NonNull<ffi::PyObject>,
        /// This is only there if Python had to wait. Then nobody can move it until the end of this.
        section: Option<&'a mut Section>,
    }

    #[inline(always)]
    fn pointer<T>(object: &Bound<'_, T>) -> NonNull<ffi::PyObject> {
        // SAFETY: there is an object behind each `Bound`.
        unsafe { NonNull::new_unchecked(object.as_ptr()) }
    }

    /// The lock of an object. Everything here has a reference to the object, or somebody has who
    /// cannot lose it meanwhile.
    #[inline(always)]
    fn lock_of<'a>(object: NonNull<ffi::PyObject>) -> &'a AtomicU8 {
        // SAFETY: each object has a lock with just one byte.
        unsafe { AtomicU8::from_ptr((&raw mut (*object.as_ptr()).ob_mutex).cast()) }
    }

    /// Takes the lock if it is free.
    #[inline(always)]
    fn take(object: NonNull<ffi::PyObject>) -> bool {
        let lock = lock_of(object);
        lock.compare_exchange(FREE, TAKEN, Ordering::Acquire, Ordering::Relaxed).is_ok()
    }

    /// Lets Python wait for the lock. It can be this thread itself that has it: some functions of
    /// Python call others while they hold one, and those can end up here. Python knows about that.
    #[cold]
    #[inline(never)]
    fn wait_for(object: NonNull<ffi::PyObject>, section: &mut Section) {
        // SAFETY: this is an object, and the section stays at its place until `end`.
        unsafe { ffi::PyCriticalSection_Begin(section.0.as_mut_ptr(), object.as_ptr()) };
    }

    /// Gives it back after `wait_for`.
    #[cold]
    #[inline(never)]
    fn end(section: &mut Section) {
        // SAFETY: Python has filled it in `wait_for`.
        unsafe { ffi::PyCriticalSection_End(section.0.as_mut_ptr()) };
    }

    /// Gives it back if somebody is waiting for it.
    #[cold]
    #[inline(never)]
    fn wake(object: NonNull<ffi::PyObject>) {
        // SAFETY: this thread has the lock of this object.
        unsafe { ffi::PyMutex_Unlock(&raw mut (*object.as_ptr()).ob_mutex) }
    }

    impl<'a> Lock<'a> {
        /// This waits if somebody else has the lock. So a thread must not have another one yet.
        #[inline(always)]
        pub fn new<T>(object: &'a Bound<'_, T>, section: &'a mut Section) -> Self {
            let object = pointer(object);
            if take(object) {
                return Lock { object, section: None };
            }
            wait_for(object, section);
            Lock { object, section: Some(section) }
        }

        /// A tuple never changes, so it does not need one.
        #[inline(always)]
        pub fn of_row(row: Row<'a, '_>, section: &'a mut Section) -> Option<Self> {
            match row {
                Row::List(list) => Some(Self::new(list, section)),
                Row::Tuple(_) => None,
            }
        }

        /// The same for an object inside of one that is locked already. This never waits. If
        /// somebody else has the lock right now, there is none.
        #[inline(always)]
        pub fn now(object: Seen<'a, '_>) -> Option<Self> {
            let object = object.object();
            // If it could not be taken, there must not even be a `Lock` for a moment, because dropping
            // that would give back the lock of somebody else.
            if take(object) { Some(Lock { object, section: None }) } else { None }
        }
    }

    impl Drop for Lock<'_> {
        #[inline(always)]
        fn drop(&mut self) {
            if let Some(section) = &mut self.section {
                return end(section);
            }
            let lock = lock_of(self.object);
            let result = lock.compare_exchange(TAKEN, FREE, Ordering::Release, Ordering::Relaxed);
            if result.is_err() {
                wake(self.object);
            }
        }
    }

    /// Does Python see it in the same way?
    pub(crate) fn are_known(py: Python<'_>) -> bool {
        // Nobody else knows this one, so there is no need to wait for anybody.
        let object = PyList::empty(py);
        let place = pointer(&object);
        let state = || {
            // SAFETY: each object has a lock.
            let is_locked = unsafe { ffi::PyMutex_IsLocked(&raw mut (*place.as_ptr()).ob_mutex) };
            (lock_of(place).load(Ordering::Relaxed), is_locked != 0)
        };
        let (free, taken) = ((FREE, false), (TAKEN, true));
        let mut is_right = state() == free;
        {
            let mut section = Section::new();
            let lock = Lock::new(&object, &mut section);
            is_right &= lock.section.is_none() && state() == taken;
        }
        is_right &= state() == free;
        let mut section = Section::new();
        wait_for(place, &mut section);
        is_right &= state() == taken;
        {
            // This thread has it already, and this must not wait forever.
            let mut section = Section::new();
            let lock = Lock::new(&object, &mut section);
            is_right &= lock.section.is_some() && state() == taken;
        }
        is_right &= state() == taken;
        end(&mut section);
        is_right && state() == free
    }
}
