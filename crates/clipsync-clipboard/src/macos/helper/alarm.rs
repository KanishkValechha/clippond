//! Wakes the main thread, at a set time or at once from another thread.

use block2::RcBlock;
use dispatch2::{
    _dispatch_source_type_timer, DispatchObject, DispatchQueue, DispatchRetained, DispatchSource,
    DispatchTime, dispatch_source_timer_flags_t,
};
use std::time::Duration;

/// Up to here somebody is waiting for a copy to arrive. Above it, the system may
/// wake us a little later, together with others.
const EXACT: Duration = Duration::from_millis(100);

/// A run loop's own timer would be simpler. But macOS fires those about 8 ms
/// late to save power, and a copy has to wait for two of them.
#[derive(Clone)]
pub struct Alarm(DispatchRetained<DispatchSource>);

impl Alarm {
    /// Calls `f` on the main thread, once its run loop runs.
    pub fn new(f: fn()) -> Self {
        let block = RcBlock::new(f);
        let strict = dispatch_source_timer_flags_t::DISPATCH_TIMER_STRICT.0 as usize;
        // SAFETY: the type and the flag belong together, and the source keeps the
        // block, which owns nothing.
        let timer = unsafe {
            let kind = &raw const _dispatch_source_type_timer;
            let timer =
                DispatchSource::new(kind.cast_mut(), 0, strict, Some(DispatchQueue::main()));
            timer.set_event_handler_with_block(RcBlock::as_ptr(&block));
            timer
        };
        timer.set_timer(DispatchTime::FOREVER, u64::MAX, 0);
        timer.activate();
        Self(timer)
    }

    pub fn ring_in(&self, wait: Option<Duration>) {
        let at = wait
            .and_then(|w| w.try_into().ok())
            .unwrap_or(DispatchTime::FOREVER);
        let leeway = wait
            .filter(|w| *w > EXACT)
            .map_or(Duration::ZERO, |w| w / 10);
        self.0
            .set_timer(at, u64::MAX, leeway.as_nanos().try_into().unwrap_or(0));
    }
}
