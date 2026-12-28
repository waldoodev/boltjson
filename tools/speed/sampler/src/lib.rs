//! The sampling profiler of bench/rust/src/prof.rs for tools/speed/py_prof.py: every few
//! microseconds a second thread looks where the first one is.
//! Only for measuring, hence the raw system calls.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread::JoinHandle;
use std::time::Instant;

/// The CONTEXT structure of 64-bit Windows, as plain bytes.
#[repr(C, align(16))]
struct Context([u8; 1232]);

unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn OpenThread(access: u32, inherit: i32, id: u32) -> isize;
    fn SuspendThread(thread: isize) -> u32;
    fn ResumeThread(thread: isize) -> u32;
    fn GetThreadContext(thread: isize, context: *mut Context) -> i32;
    fn SetThreadAffinityMask(thread: isize, mask: usize) -> usize;
}

static DONE: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
static SAMPLER: Mutex<Option<JoinHandle<BTreeMap<u64, u64>>>> = Mutex::new(None);

/// Looks at the thread that calls this from now on, and keeps it on one fast core.
#[unsafe(no_mangle)]
pub extern "C" fn sampler_start() {
    // Allowed to suspend, read the registers and set the core.
    let thread = unsafe { OpenThread(0x0002 | 0x0008 | 0x0020 | 0x0040, 0, GetCurrentThreadId()) };
    unsafe { SetThreadAffinityMask(thread, 1 << 8) };
    DONE.store(false, Relaxed);
    let sampler = std::thread::spawn(move || {
        let mut hits = BTreeMap::new();
        let mut context = Context([0; 1232]);
        while !DONE.load(Relaxed) {
            let wait = Instant::now();
            while wait.elapsed().as_nanos() < 60_000 {
                std::hint::spin_loop();
            }
            context.0[0x30..0x34].copy_from_slice(&0x0010_0001u32.to_le_bytes());
            // Nothing else may happen while the thread is suspended: it could be
            // holding the lock of the memory allocator.
            let ok = unsafe {
                SuspendThread(thread);
                let ok = GetThreadContext(thread, &mut context);
                ResumeThread(thread);
                ok
            };
            if ok != 0 && !PAUSED.load(Relaxed) {
                let at = u64::from_le_bytes(context.0[0xF8..0x100].try_into().unwrap());
                *hits.entry(at).or_insert(0) += 1;
            }
        }
        hits
    });
    *SAMPLER.lock().unwrap() = Some(sampler);
}

/// Nothing counts while this is not 0.
#[unsafe(no_mangle)]
pub extern "C" fn sampler_pause(is_paused: u32) {
    PAUSED.store(is_paused != 0, Relaxed);
}

/// Writes pairs of an address and how often it was seen. Returns how many numbers these are.
///
/// # Safety
/// There has to be room for `room` numbers at `out`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sampler_stop(out: *mut u64, room: usize) -> usize {
    DONE.store(true, Relaxed);
    let hits = SAMPLER.lock().unwrap().take().map(|thread| thread.join().unwrap());
    let numbers: Vec<u64> = hits.into_iter().flatten().flat_map(|(at, n)| [at, n]).collect();
    let count = numbers.len().min(room);
    unsafe { std::ptr::copy_nonoverlapping(numbers.as_ptr(), out, count) };
    count
}
