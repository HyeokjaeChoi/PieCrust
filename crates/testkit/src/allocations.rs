//! Counts what the current thread allocates, and what all threads hold together.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, Ordering};

/// Bytes that are allocated in the whole process.
static HELD: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
    static LIVE: Cell<isize> = const { Cell::new(0) };
}

/// The system allocator with a count for each thread. Install it in a test binary:
///
/// ```
/// use piecrust_testkit::CountingAllocator;
///
/// #[global_allocator]
/// static ALLOCATOR: CountingAllocator = CountingAllocator;
///
/// let before = CountingAllocator::calls();
/// drop(std::hint::black_box(Box::new(1)));
/// assert_eq!(CountingAllocator::calls() - before, 1);
/// ```
#[derive(Debug, Clone, Copy)]
pub struct CountingAllocator;

impl CountingAllocator {
    /// How often this thread asked for memory: new, or more of it.
    pub fn calls() -> usize {
        CALLS.get()
    }

    /// Bytes that this thread allocated and has not freed. What another thread freed still
    /// counts here.
    pub fn live() -> isize {
        LIVE.get()
    }

    /// Bytes that the whole process has allocated and not freed, whichever thread did it. What the
    /// allocator itself keeps back for later does not count.
    pub fn held() -> isize {
        HELD.load(Ordering::Relaxed)
    }
}

/// `try_with`, because a thread still frees memory while it ends.
fn count(calls: usize, bytes: isize) {
    HELD.fetch_add(bytes, Ordering::Relaxed);
    let _gone = CALLS.try_with(|count| count.set(count.get() + calls));
    let _gone = LIVE.try_with(|live| live.set(live.get() + bytes));
}

fn size(bytes: usize) -> isize {
    isize::try_from(bytes).unwrap_or(isize::MAX)
}

// SAFETY: every call goes to the system allocator unchanged. Counting touches only `Cell`s that
// need neither memory nor a destructor.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(1, size(layout.size()));
        // SAFETY: the caller keeps the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        count(0, -size(layout.size()));
        // SAFETY: the caller keeps the contract of `dealloc`, and `memory` came from `System`.
        unsafe { System.dealloc(memory, layout) }
    }

    unsafe fn realloc(&self, memory: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(1, size(new_size) - size(layout.size()));
        // SAFETY: the caller keeps the contract of `realloc`, and `memory` came from `System`.
        unsafe { System.realloc(memory, layout, new_size) }
    }
}
