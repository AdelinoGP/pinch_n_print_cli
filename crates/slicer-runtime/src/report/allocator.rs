//! Host-side accounting allocator.
//!
//! `AccountingAllocator<A>` wraps any `GlobalAlloc` and, when the `ENABLED`
//! flag is set, records per-thread bytes-in-use deltas around the currently
//! active bracket scope. The collector pushes a scope key (`u32`) onto the
//! thread-local `CTX` slot at bracket start and reads the accumulated delta
//! at bracket end.
//!
//! When disabled (the default), the fast path is a single relaxed atomic
//! load per allocation, then forwarding to the wrapped allocator — there is
//! no locking and no map lookup.
//!
//! WASM linear memory is **not** measured here. wasmtime allocates linear
//! memory via mmap directly, bypassing `GlobalAlloc`. v1 of the report
//! sets `wasm_delta = 0`; see `docs/16_slicer_report.md`.

use std::alloc::{GlobalAlloc, Layout};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// Global enable flag. Default off; set to `true` by `enable()` before any
/// bracket-pushing happens. When false, all `alloc`/`dealloc` paths reduce
/// to one relaxed atomic load and a forward to `inner`.
static ENABLED: AtomicBool = AtomicBool::new(false);

/// Monotonically increasing scope-key generator.
static NEXT_KEY: AtomicU32 = AtomicU32::new(1);

/// Live total bytes in use across all scopes (debug / smoke metric).
static TOTAL_BYTES: AtomicI64 = AtomicI64::new(0);

/// Process-wide peak bytes observed (informational).
static PEAK_BYTES: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// Current bracket scope on this thread, or `None` if none is active.
    /// Stored as a stack so nested brackets (stage → module) restore the
    /// parent on pop.
    static CTX_STACK: Cell<Option<Vec<u32>>> = const { Cell::new(None) };
    /// Re-entrancy guard: when account()'s hashmap path itself allocates,
    /// recursive entries must short-circuit so we don't deadlock the
    /// stats mutex or stack-overflow.
    static IN_ACCOUNTING: Cell<bool> = const { Cell::new(false) };
}

/// Per-scope statistics flushed at scope close.
#[derive(Debug, Clone, Copy, Default)]
pub struct MemStats {
    /// Current bytes in use (signed; may dip negative if pre-scope
    /// allocations are freed inside the scope).
    pub current: i64,
    /// Peak bytes in use observed during the scope's lifetime.
    pub peak: u64,
    /// Sum of all allocation requests (gross, including ones later freed).
    pub total_alloc: u64,
}

fn stats_map() -> &'static Mutex<HashMap<u32, MemStats>> {
    static MAP: OnceLock<Mutex<HashMap<u32, MemStats>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Packet 08 (X-BUG-03): RAII guard for the `IN_ACCOUNTING` re-entrancy flag.
/// Constructed by `account` via [`AccountingGuard::enter`]; `Drop` clears the
/// flag, so an unwind anywhere inside the bracket cannot leave the thread
/// permanently un-accounted (the old code cleared the flag on the success path
/// only). Naming the guard lets the tests prove the unwind behaviour directly
/// instead of provoking an overflow inside the allocator.
struct AccountingGuard;

impl AccountingGuard {
    /// Sets `IN_ACCOUNTING` and returns the guard, or `None` when the flag is
    /// already set (a re-entrant `account` entry, which must short-circuit).
    fn enter() -> Option<Self> {
        IN_ACCOUNTING.with(|cell| {
            if cell.get() {
                None
            } else {
                cell.set(true);
                Some(Self)
            }
        })
    }
}

impl Drop for AccountingGuard {
    fn drop(&mut self) {
        IN_ACCOUNTING.with(|cell| cell.set(false));
    }
}

/// Packet 08 (X-BUG-04, non-deadlock half): RAII guard owning the detached
/// `CTX_STACK` value. `account` detaches the stack before the mutex lookup so
/// a re-entrant entry never sees a half-updated stack; the guard restores it
/// on `Drop` as a value move with no allocation, so an unwind cannot silently
/// empty the thread's scope stack (the old code re-attached it on the success
/// path only). Preserves `account`'s re-entrancy precondition: while the guard
/// holds the stack, `IN_ACCOUNTING` is still set, so re-entrant entries
/// short-circuit before touching `CTX_STACK`.
struct CtxStackGuard {
    stack: Option<Vec<u32>>,
}

impl CtxStackGuard {
    /// Detaches the thread's scope stack, leaving `None` in the cell.
    fn take() -> Self {
        Self {
            stack: CTX_STACK.with(|cell| cell.take()),
        }
    }

    /// The current (top) scope key, if any.
    fn top(&self) -> Option<u32> {
        self.stack.as_ref().and_then(|stack| stack.last().copied())
    }
}

impl Drop for CtxStackGuard {
    fn drop(&mut self) {
        CTX_STACK.with(|cell| cell.set(self.stack.take()));
    }
}

/// Allocator wrapper. Set `#[global_allocator]` to an instance of this in
/// each binary that wants accounting.
pub struct AccountingAllocator<A> {
    inner: A,
}

impl<A> AccountingAllocator<A> {
    /// Wrap an underlying allocator.
    pub const fn new(inner: A) -> Self {
        Self { inner }
    }
}

unsafe impl<A: GlobalAlloc> GlobalAlloc for AccountingAllocator<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { self.inner.alloc(layout) };
        if !ptr.is_null() && ENABLED.load(Ordering::Relaxed) {
            account(layout.size() as i64);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if ENABLED.load(Ordering::Relaxed) {
            account(-(layout.size() as i64));
        }
        unsafe { self.inner.dealloc(ptr, layout) };
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { self.inner.alloc_zeroed(layout) };
        if !ptr.is_null() && ENABLED.load(Ordering::Relaxed) {
            account(layout.size() as i64);
        }
        ptr
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = unsafe { self.inner.realloc(ptr, layout, new_size) };
        if !new_ptr.is_null() && ENABLED.load(Ordering::Relaxed) {
            let delta = new_size as i64 - layout.size() as i64;
            if delta != 0 {
                account(delta);
            }
        }
        new_ptr
    }
}

fn account(delta: i64) {
    // Re-entrancy guard: if account() itself allocates (HashMap growth,
    // Mutex internals), recursive entries fall through without touching
    // shared state to avoid deadlock. The guard clears the flag on drop, so
    // an unwind between entry and exit cannot leave the thread permanently
    // un-accounted (packet 08, X-BUG-03).
    let Some(_accounting) = AccountingGuard::enter() else {
        return;
    };

    let new_total = TOTAL_BYTES.fetch_add(delta, Ordering::Relaxed) + delta;
    if delta > 0 {
        let nt = new_total.max(0) as u64;
        PEAK_BYTES.fetch_max(nt, Ordering::Relaxed);
    }

    // Attribute to current scope (if any). The guard owns the detached stack
    // and restores it on drop, so an unwind cannot silently empty the scope
    // stack (packet 08, X-BUG-04's non-deadlock half). Drop order matters:
    // `ctx` is declared after `_accounting`, so the stack is restored before
    // the re-entrancy flag clears — the same order as the old inline code.
    let ctx = CtxStackGuard::take();
    if let Some(key) = ctx.top() {
        if let Ok(mut map) = stats_map().lock() {
            let entry = map.entry(key).or_default();
            entry.current += delta;
            if delta > 0 {
                entry.total_alloc += delta as u64;
                if entry.current > 0 && (entry.current as u64) > entry.peak {
                    entry.peak = entry.current as u64;
                }
            }
        }
    }
}

/// Enable accounting. Idempotent.
pub fn enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

/// Disable accounting. Idempotent. Existing scopes remain in the stats map
/// but no further deltas will be recorded.
pub fn disable() {
    ENABLED.store(false, Ordering::Relaxed);
}

/// Is accounting currently enabled?
pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Process-wide peak observed bytes in use.
pub fn peak_bytes() -> u64 {
    PEAK_BYTES.load(Ordering::Relaxed)
}

/// Open a new scope. Returns the scope key; pass it to [`pop_scope`] when
/// the bracket closes. Nested scopes are supported (stack semantics).
pub fn push_scope() -> u32 {
    let key = NEXT_KEY.fetch_add(1, Ordering::Relaxed);
    CTX_STACK.with(|cell| {
        let mut stack = cell.take().unwrap_or_default();
        stack.push(key);
        cell.set(Some(stack));
    });
    key
}

/// Close a scope and return its accumulated stats. Returns
/// `MemStats::default()` if no scope was open or if accounting was
/// disabled at scope time.
pub fn pop_scope(key: u32) -> MemStats {
    CTX_STACK.with(|cell| {
        let mut stack = cell.take().unwrap_or_default();
        // Defensive: only pop if the top matches; out-of-order pops are a bug.
        if stack.last() == Some(&key) {
            stack.pop();
        }
        if stack.is_empty() {
            cell.set(None);
        } else {
            cell.set(Some(stack));
        }
    });
    if let Ok(mut map) = stats_map().lock() {
        map.remove(&key).unwrap_or_default()
    } else {
        MemStats::default()
    }
}

#[cfg(test)]
mod tests {
    use std::alloc::System;

    use super::*;

    /// Serializes every test that reads or toggles the process-global
    /// `ENABLED` flag (`is_enabled`, `enable`, `disable`). Poisoning is
    /// deliberately tolerated: a panicking test's own assertion is the failure
    /// to report, and a poison-panic in the next test would hide it.
    static ENABLED_LOCK: Mutex<()> = Mutex::new(());

    fn enabled_guard() -> std::sync::MutexGuard<'static, ()> {
        ENABLED_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Restores the process-global `ENABLED` flag on every exit path, including
    /// a panic between `enable()` and the end of a test. Without it a failed
    /// assertion would leave accounting enabled for the rest of the binary and
    /// turn later tests into misleading failures.
    struct DisableOnDrop;

    impl Drop for DisableOnDrop {
        fn drop(&mut self) {
            disable();
        }
    }

    #[test]
    fn enable_disable_round_trip() {
        let _guard = enabled_guard();
        assert!(!is_enabled());
        enable();
        assert!(is_enabled());
        disable();
        assert!(!is_enabled());
    }

    #[test]
    fn push_pop_returns_default_when_disabled() {
        // `ENABLED` is process-global, so hold the lock for the whole body:
        // the disabled window below must not be opened by a concurrent
        // `enable()`. Allocations go through an `AccountingAllocator` wrapping
        // `System` directly, so no other test's global allocator is involved.
        let _guard = enabled_guard();
        let allocator = AccountingAllocator::new(System);
        let layout = Layout::from_size_align(64, 8).expect("valid 64-byte layout");
        assert!(!is_enabled(), "disabled path starts from the default flag");

        // Disabled: with a scope open, `alloc`/`dealloc` forward without
        // calling `account`, so nothing is attributed to the scope.
        let key = push_scope();
        // SAFETY: `layout` has non-zero size; the pointer is checked before
        // use and released with the identical layout before the scope closes.
        let ptr = unsafe { GlobalAlloc::alloc(&allocator, layout) };
        assert!(!ptr.is_null(), "64-byte System allocation must succeed");
        // SAFETY: `ptr` came from this allocator with this layout.
        unsafe { GlobalAlloc::dealloc(&allocator, ptr, layout) };
        let disabled = pop_scope(key);
        assert_eq!(disabled.current, 0);
        assert_eq!(disabled.peak, 0);
        assert_eq!(disabled.total_alloc, 0);

        // Contrast: the same 64-byte request is recorded once accounting is on.
        enable();
        // Any panic from here on still restores the flag for the rest of the binary.
        let disable_on_drop = DisableOnDrop;
        let key = push_scope();
        // SAFETY: `layout` has non-zero size; the pointer is checked before
        // use and released with the identical layout before the scope closes.
        let ptr = unsafe { GlobalAlloc::alloc(&allocator, layout) };
        assert!(!ptr.is_null(), "64-byte System allocation must succeed");
        // SAFETY: `ptr` came from this allocator with this layout.
        unsafe { GlobalAlloc::dealloc(&allocator, ptr, layout) };
        let enabled = pop_scope(key);
        drop(disable_on_drop);

        assert_eq!(enabled.total_alloc, 64);
        assert_eq!(enabled.current, 0, "dealloc inside the scope nets to zero");
        assert_eq!(enabled.peak, 64, "the 64-byte alloc is the scope peak");
    }

    #[test]
    fn nested_scopes_pop_in_lifo_order() {
        // `account` is private to the parent module; `use super::*` reaches it.
        // Each scope carries its own accumulator, so the inner pop returns only
        // the inner deltas and the outer accumulator resumes afterwards.
        // No `ENABLED_LOCK` here: `account` never consults `ENABLED`, and both
        // the scope stack and the per-key stats are private to this thread/key.
        let a = push_scope();
        account(100);
        let b = push_scope();
        account(30);

        let b_stats = pop_scope(b);
        assert_eq!(
            (b_stats.current, b_stats.peak, b_stats.total_alloc),
            (30, 30, 30),
            "inner scope must carry only its own deltas"
        );

        account(-50);
        let a_stats = pop_scope(a);
        assert_eq!(
            (a_stats.current, a_stats.peak, a_stats.total_alloc),
            (50, 100, 100),
            "outer scope resumes after the inner pop; a negative delta lowers \
             `current` but not `peak` or `total_alloc`"
        );
    }

    /// AC-12 (packet 08, X-BUG-03): `account` clears `IN_ACCOUNTING` on
    /// unwinding. The test exercises the real `AccountingGuard` — the same
    /// type `account` enters — rather than a copy of its logic: a panic raised
    /// while the guard is alive, caught by `catch_unwind` in the same thread,
    /// must leave the flag reading `false`, and a following `account(1)` must
    /// attribute to the still-open scope. Holding the guard must also make a
    /// nested `account` short-circuit, proving `account` consults the flag the
    /// guard owns.
    #[test]
    fn accounting_guard_clears_reentrancy_flag_on_unwind() {
        let key = push_scope();

        // While the guard holds the flag, `account` re-enters and
        // short-circuits without attributing.
        {
            let _guard = AccountingGuard::enter().expect("first entry acquires the flag");
            account(1000);
        }
        let stats = pop_scope(key);
        assert_eq!(
            (stats.current, stats.total_alloc),
            (0, 0),
            "account must short-circuit while the guard holds the flag"
        );

        // A panic raised while the guard is alive unwinds through its Drop.
        let key = push_scope();
        let result = std::panic::catch_unwind(|| {
            let _guard = AccountingGuard::enter().expect("entry acquires the flag");
            panic!("provoked unwind while AccountingGuard is alive");
        });
        assert!(result.is_err(), "the provoked panic must unwind");
        assert!(
            !IN_ACCOUNTING.with(|cell| cell.get()),
            "IN_ACCOUNTING must read false after the unwind"
        );

        // A following account(1) still attributes to the open scope.
        account(1);
        let stats = pop_scope(key);
        assert_eq!(
            (stats.current, stats.total_alloc),
            (1, 1),
            "account(1) after the unwind must attribute to the open scope"
        );
    }

    /// AC-13 (packet 08, X-BUG-04 non-deadlock half): `account` restores the
    /// thread's scope stack on unwinding. The test exercises the real
    /// `CtxStackGuard` — the same type `account` uses to detach the stack. A
    /// panic raised while the guard holds the detached stack, caught by
    /// `catch_unwind` in the same thread, must leave `CTX_STACK` holding the
    /// pushed key, and `pop_scope(key)` must return the deltas recorded before
    /// the panic.
    #[test]
    fn accounting_ctx_guard_restores_scope_stack_on_unwind() {
        let key = push_scope();
        account(7);

        let result = std::panic::catch_unwind(|| {
            let _guard = CtxStackGuard::take();
            panic!("provoked unwind while CtxStackGuard holds the detached stack");
        });
        assert!(result.is_err(), "the provoked panic must unwind");

        // CTX_STACK still holds the pushed key (read via a take/set value
        // move, no clone).
        let top = CTX_STACK.with(|cell| {
            let stack = cell.take();
            let top = stack.as_ref().and_then(|s| s.last().copied());
            cell.set(stack);
            top
        });
        assert_eq!(
            top,
            Some(key),
            "the unwind must not empty the thread's scope stack"
        );

        // The deltas recorded before the panic are still attributed.
        let stats = pop_scope(key);
        assert_eq!(
            (stats.current, stats.peak, stats.total_alloc),
            (7, 7, 7),
            "pop_scope must return the deltas recorded before the panic"
        );
    }
}
