//! The system's allocator, counting: what is allocated now, in bytes and in
//! allocations, and the most bytes allocated at one time. A measuring test
//! makes it the binary's allocator (`#[global_allocator] static ALLOC:
//! Counting = Counting;`), so a binary holds one such test.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicI64, Ordering};

/// The system's allocator, counting what it allocates and frees.
#[derive(Debug)]
pub struct Counting;

static BYTES: AtomicI64 = AtomicI64::new(0);
static ALLOCATIONS: AtomicI64 = AtomicI64::new(0);
static MOST: AtomicI64 = AtomicI64::new(0);

impl Counting {
    /// Bytes allocated and not freed.
    pub fn bytes() -> i64 {
        BYTES.load(Ordering::SeqCst)
    }

    /// Allocations not freed.
    pub fn allocations() -> i64 {
        ALLOCATIONS.load(Ordering::SeqCst)
    }

    /// The most bytes allocated at one time since [`Self::most_from_now`].
    pub fn most() -> i64 {
        MOST.load(Ordering::SeqCst)
    }

    /// Count the most from what is allocated now, which it gives.
    pub fn most_from_now() -> i64 {
        let now = Self::bytes();
        MOST.store(now, Ordering::SeqCst);
        now
    }

    fn grown(by: i64) {
        let now = BYTES.fetch_add(by, Ordering::Relaxed) + by;
        MOST.fetch_max(now, Ordering::Relaxed);
    }
}

#[expect(
    unsafe_code,
    reason = "an allocator implements an unsafe trait: it counts what the system's allocator does"
)]
// SAFETY: every call is the system allocator's, only counted.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        Self::grown(layout.size() as i64);
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller's contract is the system allocator's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        BYTES.fetch_sub(layout.size() as i64, Ordering::Relaxed);
        ALLOCATIONS.fetch_sub(1, Ordering::Relaxed);
        // SAFETY: `ptr` was allocated by `alloc` above with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        Self::grown(new_size as i64 - layout.size() as i64);
        // SAFETY: the caller's contract is the system allocator's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// Resident bytes of this process, where the system says (Linux).
pub fn resident() -> Option<i64> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: i64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages * 4096)
}
