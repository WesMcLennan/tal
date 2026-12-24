//! Sharing work between several threads without letting luck change the
//! answer.
//!
//! A thread is a line of work that runs at the same time as others, each on
//! its own processor core. Which thread finishes first changes from run to
//! run. Decimal sums are rounded after every addition, so adding the same
//! numbers in another order can change the last digit. If the order depended
//! on which thread was quicker, two runs with the same seed would drift apart.
//!
//! So the work is first cut into pieces in a fixed way. Free threads take the
//! next piece from the pile, and the answers are put back in the order of the
//! pieces. Timing decides who does a piece, never what comes out. As a bonus,
//! the number of threads does not change the answer either.
//!
//! Taking pieces from a pile, instead of giving every thread an equal part
//! up front, matters on this kind of laptop. It has two fast cores and four
//! slow ones, and with equal parts the fast ones would spend most of their
//! time waiting.

use std::sync::Mutex;
use std::thread;

/// Runs `work` on every item, on up to `threads` threads, and returns the
/// answers in the order of the items.
pub fn in_order<T, A>(threads: usize, items: Vec<T>, work: impl Fn(T) -> A + Sync) -> Vec<A>
where
    T: Send,
    A: Send,
{
    let count = items.len();
    let mut answers: Vec<Option<A>> = Vec::new();
    answers.resize_with(count, || None);

    // The pile: every item together with the one place its answer belongs.
    // The lock makes sure that no two threads take the same item.
    let pile = Mutex::new(items.into_iter().zip(answers.iter_mut()));
    let worker = || loop {
        let taken = pile.lock().expect("another thread failed while taking work").next();
        match taken {
            Some((item, place)) => *place = Some(work(item)),
            None => break,
        }
    };
    thread::scope(|scope| {
        // This thread works too, so one fewer has to be started.
        for _ in 1..threads.min(count) {
            scope.spawn(worker);
        }
        worker();
    });
    drop(pile);

    answers
        .into_iter()
        .map(|answer| answer.expect("every item was worked on"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn answers_come_back_in_order_whatever_the_timing() {
        for threads in [1, 2, 3] {
            // Later items finish sooner, so finishing order is not item order.
            let items: Vec<u64> = (0..12).collect();
            let answers = in_order(threads, items, |i| {
                thread::sleep(Duration::from_millis(12 - i));
                i * i
            });
            assert_eq!(answers, (0..12).map(|i| i * i).collect::<Vec<u64>>());
        }
    }

    #[test]
    fn every_item_is_done_exactly_once() {
        let calls = AtomicUsize::new(0);
        let answers = in_order(3, (0..500).collect::<Vec<usize>>(), |i| {
            calls.fetch_add(1, Ordering::Relaxed);
            i
        });
        assert_eq!(calls.load(Ordering::Relaxed), 500);
        assert_eq!(answers, (0..500).collect::<Vec<usize>>());
        assert!(in_order(3, Vec::<u8>::new(), |b| b).is_empty());
    }

    #[test]
    fn several_threads_really_run_at_the_same_time() {
        // Two items that each wait until the other one has started. On a
        // single thread this could never finish; the time limit turns that
        // into a failure instead of a hang.
        let started = AtomicUsize::new(0);
        let met = in_order(2, vec![(), ()], |()| {
            started.fetch_add(1, Ordering::SeqCst);
            for _ in 0..5_000 {
                if started.load(Ordering::SeqCst) == 2 {
                    return true;
                }
                thread::sleep(Duration::from_millis(1));
            }
            false
        });
        assert_eq!(met, vec![true, true]);
    }
}
