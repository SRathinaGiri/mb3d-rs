//! What the two glow point renderers share: worker threads with live progress
//! and a stop switch, and their random numbers.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

/// The error of a render stopped through its stop switch.
pub const CANCELLED: &str = "cancelled";

/// Work counter and stop switch shared by one stage's worker threads.
pub(crate) struct Work<'a> {
    done: AtomicUsize,
    cancel: Option<&'a AtomicBool>,
}

impl Work<'_> {
    /// Counts `n` more units of work done; an error once the render is to
    /// stop. Workers call it every few hundred samples (or once per row).
    pub(crate) fn tick(&self, n: usize) -> Result<(), String> {
        self.done.fetch_add(n, Ordering::Relaxed);
        if self.cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(CANCELLED.into());
        }
        Ok(())
    }
}

/// Runs `f(worker, work)` on `threads` threads. Meanwhile the calling
/// thread reports progress: `units` of work (as counted by [`Work::tick`])
/// fill the range `span` of the whole render's 1000 thousandths. The
/// progress callback therefore runs on the calling thread only.
pub(crate) fn run<T: Send>(
    threads: usize,
    units: usize,
    span: (usize, usize),
    cancel: Option<&AtomicBool>,
    progress: &impl Fn(usize, usize),
    f: impl Fn(usize, &Work) -> Result<T, String> + Sync,
) -> Result<Vec<T>, String> {
    let work = Work {
        done: AtomicUsize::new(0),
        cancel,
    };
    let report = || {
        let done = work.done.load(Ordering::Relaxed).min(units);
        progress(span.0 + (span.1 - span.0) * done / units.max(1), 1000);
    };
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads.max(1))
            .map(|worker| {
                let (f, work) = (&f, &work);
                scope.spawn(move || f(worker, work))
            })
            .collect();
        while !handles.iter().all(|h| h.is_finished()) {
            report();
            std::thread::sleep(Duration::from_millis(25));
        }
        report();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| Err("a glow worker panicked".into())))
            .collect()
    })
}

pub(crate) struct SplitMix64(pub u64);

impl SplitMix64 {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }

    /// Uniform in -1..1.
    pub(crate) fn signed(&mut self) -> f64 {
        let unit = (self.next() >> 11) as f64 * (1.0 / ((1u64 << 53) as f64));
        unit * 2.0 - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_switch_ends_the_workers() {
        let stop = AtomicBool::new(true);
        let r = run(4, 100, (0, 1000), Some(&stop), &|_, _| {}, |_, w| {
            w.tick(1)?;
            Ok(())
        });
        assert_eq!(r.unwrap_err(), CANCELLED);
    }

    #[test]
    fn progress_ends_at_the_end_of_its_span() {
        let last = AtomicUsize::new(0);
        run(3, 30, (400, 1000), None, &|d, n| {
            assert_eq!(n, 1000);
            last.store(d, Ordering::Relaxed);
        }, |_, w| w.tick(10))
        .unwrap();
        assert_eq!(last.load(Ordering::Relaxed), 1000);
    }
}
