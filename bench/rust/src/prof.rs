//! A small sampling profiler: every few microseconds a second thread looks where
//! the first one is. tools/speed/prof.py turns the addresses into source lines.
//! Only for this test program, hence the raw system calls.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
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
    fn GetModuleHandleW(name: *const u16) -> isize;
}

pub fn run(ms: f64, mut f: impl FnMut()) {
    static DONE: AtomicBool = AtomicBool::new(false);
    // Allowed to suspend, read the registers and set the core.
    let thread = unsafe { OpenThread(0x0002 | 0x0008 | 0x0020 | 0x0040, 0, GetCurrentThreadId()) };
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as u64;
    unsafe { SetThreadAffinityMask(thread, 1 << 8) };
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
            if ok != 0 {
                let at = u64::from_le_bytes(context.0[0xF8..0x100].try_into().unwrap());
                *hits.entry(at.wrapping_sub(base)).or_insert(0u32) += 1;
            }
        }
        hits
    });
    // The first times take longer.
    for _ in 0..100 {
        f();
    }
    let start = Instant::now();
    for _ in 0..100 {
        f();
    }
    // Looking at the clock should not be a part of the picture.
    let batch = 2_000_000 / (start.elapsed().as_nanos() as u64).clamp(1, 2_000_000);
    while start.elapsed().as_secs_f64() * 1e3 < ms {
        for _ in 0..batch.max(1) {
            f();
        }
    }
    DONE.store(true, Relaxed);
    for name in ["ntdll.dll", "KERNEL32.DLL", "KERNELBASE.dll", "VCRUNTIME140.dll", "ucrtbase.dll"] {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let at = unsafe { GetModuleHandleW(wide.as_ptr()) } as u64;
        if at != 0 {
            println!("@{name}\t{:x}", at.wrapping_sub(base).wrapping_add(0x1_4000_0000));
        }
    }
    for (at, count) in sampler.join().unwrap() {
        println!("{:x}\t{count}", at.wrapping_add(0x1_4000_0000));
    }
}
