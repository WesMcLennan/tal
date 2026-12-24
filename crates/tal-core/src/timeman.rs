//! Time management: deciding how long to think about one move.
//!
//! In a timed game the engine has a clock, like a human player. Think too
//! little and it plays badly; think too long and it loses on time. This file
//! turns "time left on my clock" into two limits for the search:
//!
//! * the **soft** limit: once roughly this much time is used, do not start
//!   looking one move deeper;
//! * the **hard** limit: stop immediately, whatever is going on.
//!
//! This is pure arithmetic. Reading the actual clock happens outside the core.

#[derive(Copy, Clone, Debug)]
pub struct Clock {
    /// Time left on our clock, in milliseconds.
    pub time_left_ms: u64,
    /// Time added to our clock after every move we make.
    pub increment_ms: u64,
    /// Moves until the next time control, if the game uses one.
    pub moves_to_go: Option<u64>,
    /// Safety margin for the delay between deciding on a move and the other
    /// program receiving it.
    pub overhead_ms: u64,
}

/// Returns (soft limit, hard limit) in milliseconds.
pub fn allocate(clock: &Clock) -> (u64, u64) {
    let available = clock.time_left_ms.saturating_sub(clock.overhead_ms).max(1);

    // Plan as if the game will last about 30 more moves, unless told otherwise.
    let moves = match clock.moves_to_go {
        Some(n) => n.clamp(1, 30) + 1,
        None => 30,
    };
    let share = available / moves;
    let bonus = clock.increment_ms * 3 / 4;

    // Never plan to use more than 70% of what is left on one move.
    let hard = (share * 4 + bonus).min(available * 7 / 10).max(1);
    let soft = (share + bonus).min(hard);
    (soft, hard)
}

/// Kept back from every plan by `allocate_better`: time for the computer to be
/// busy with something else at a bad moment.
const RESERVE_MS: u64 = 200;

/// The limits for the switch `better_clock`, in the same form as `allocate`.
///
/// With that switch on, the search really uses the soft limit, and often some
/// more, because it finishes the pass it is in. So this plan is more careful
/// than the old one. The rule:
///
/// 1. Keep back a reserve of 200 ms and the delay (`overhead_ms`) of this move.
///    If the increment does not pay for the delays of the later moves, keep
///    them back too. But never keep back more than nine tenths of the clock,
///    because then Tal would have to move without thinking.
/// 2. Soft limit: a thirtieth of the rest, plus **half** of the increment.
/// 3. Hard limit: four times that thirtieth, plus half of the increment, and
///    never more than half of the rest.
///
/// (A thirtieth, because the plan is for 30 more moves. If the next time
/// control is closer than that, it is for the moves up to there.)
///
/// Why half of the increment: in a trial a move took about 1.7 times its soft
/// limit on average. Half of the increment times 1.7 is less than the
/// increment, so in a long game the clock stops falling before it is empty.
/// That is so even if every single move runs into its hard limit: then the
/// clock settles at 3.75 increments plus the reserve and the delay. With 80 ms
/// per move that is half a second.
///
/// Without an increment no rule can promise that much: every move costs time,
/// so a game that never ends is lost on time in the end. But long before that
/// this plan thinks for only a few milliseconds per move.
pub fn allocate_better(clock: &Clock) -> (u64, u64) {
    let moves = match clock.moves_to_go {
        Some(n) => n.clamp(1, 30) + 1,
        None => 30,
    };

    let unpaid_delay = clock.overhead_ms.saturating_sub(clock.increment_ms);
    let keep_back = RESERVE_MS + clock.overhead_ms + unpaid_delay * (moves - 1);
    let rest = clock.time_left_ms.saturating_sub(keep_back).max(clock.time_left_ms / 10).max(1);

    let share = rest / moves;
    let bonus = clock.increment_ms / 2;
    let hard = (share * 4 + bonus).min(rest / 2).max(1);
    let soft = (share + bonus).min(hard);
    (soft, hard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_sensible_at_the_start_of_a_ten_second_game() {
        let (soft, hard) = allocate(&Clock {
            time_left_ms: 10_000,
            increment_ms: 100,
            moves_to_go: None,
            overhead_ms: 20,
        });
        assert!(soft >= 200 && soft <= 600, "soft = {soft}");
        assert!(hard >= soft && hard <= 2_000, "hard = {hard}");
    }

    #[test]
    fn never_plans_to_use_more_time_than_is_left() {
        for time_left in [0, 1, 5, 20, 50, 100, 500, 3_000, 60_000] {
            for increment in [0, 100, 1_000] {
                for moves_to_go in [None, Some(1), Some(40)] {
                    let clock =
                        Clock { time_left_ms: time_left, increment_ms: increment, moves_to_go, overhead_ms: 20 };
                    let (soft, hard) = allocate(&clock);
                    assert!(soft <= hard);
                    assert!(hard >= 1);
                    assert!(hard + clock.overhead_ms <= time_left.max(clock.overhead_ms + 1));
                }
            }
        }
    }

    /// Time left, increment, moves to go, then the soft and the hard limit.
    type Example = (u64, u64, Option<u64>, u64, u64);

    fn check(plan: fn(&Clock) -> (u64, u64), examples: &[Example]) {
        for &(time_left_ms, increment_ms, moves_to_go, soft, hard) in examples {
            let clock = Clock { time_left_ms, increment_ms, moves_to_go, overhead_ms: 20 };
            assert_eq!(plan(&clock), (soft, hard), "{clock:?}");
        }
    }

    /// With the switch `better_clock` off nothing may change, not even by a
    /// millisecond. Worked out by hand from the rule of version 0.1.0.
    #[test]
    fn the_old_plan_is_what_it_always_was() {
        check(
            allocate,
            &[
                (8_000, 80, None, 326, 1_124),
                (60_000, 600, None, 2_449, 8_446),
                (500, 80, None, 76, 124),
                (100, 1_000, None, 56, 56),
                (60_000, 0, Some(40), 1_934, 7_736),
                (5_000, 0, Some(1), 2_490, 3_486),
                (0, 0, None, 0, 1),
            ],
        );
    }

    #[test]
    fn the_better_plan_follows_its_rule() {
        check(
            allocate_better,
            &[
                // 8,000 less 200 less 20 is 7,780. A thirtieth of that is 259,
                // and half of the increment 40.
                (8_000, 80, None, 299, 1_076),
                (60_000, 600, None, 2_292, 8_268),
                (500, 80, None, 49, 76),
                // A tenth of the clock is always there to think with: 10 ms.
                // An increment that has not been earned yet does not help.
                (100, 1_000, None, 5, 5),
                // Without an increment the plan leaves 20 ms for each of the
                // 30 moves to come: 3,000 less 200 less 600 is 2,200.
                (3_000, 0, None, 73, 292),
                // 700 is less than what it wants to keep back. So it plans
                // with a tenth, which is 70.
                (700, 0, None, 2, 8),
                (60_000, 0, Some(40), 1_909, 7_636),
                // The last move before the next time control: half of the rest.
                (5_000, 0, Some(1), 2_380, 2_380),
                (0, 0, None, 0, 1),
            ],
        );
    }

    #[test]
    fn the_better_plan_never_touches_what_is_kept_back() {
        for time_left_ms in (0..2_000).chain([3_000, 8_000, 60_000, 600_000, 7_200_000]) {
            for increment_ms in [0, 10, 80, 600, 5_000, 60_000] {
                for moves_to_go in [None, Some(1), Some(2), Some(40), Some(1_000)] {
                    for overhead_ms in [0, 20, 1_000] {
                        let clock = Clock { time_left_ms, increment_ms, moves_to_go, overhead_ms };
                        let (soft, hard) = allocate_better(&clock);
                        assert!(soft <= hard && hard >= 1, "{clock:?}");
                        // At most half of what is left without the reserve and
                        // the delay, or a twentieth of the clock.
                        let rest = time_left_ms.saturating_sub(200 + overhead_ms).max(time_left_ms / 10);
                        assert!(hard <= (rest / 2).max(1), "{clock:?} gives {hard}");
                    }
                }
            }
        }
    }

    /// Plays against the clock for up to 500 moves. `thinks` says how long a
    /// move takes that has these limits, and on top of that every answer
    /// arrives `late`. Returns the least time that was ever left at the end of
    /// a move, before the increment is added, and the number of moves made in
    /// time.
    fn play(start_ms: u64, increment_ms: u64, late: u64, thinks: fn(u64, u64) -> u64) -> (u64, u32) {
        let mut time_left_ms = start_ms;
        let mut least = u64::MAX;
        for moves_made in 0..500 {
            let clock = Clock { time_left_ms, increment_ms, moves_to_go: None, overhead_ms: 20 };
            let (soft, hard) = allocate_better(&clock);
            let used = thinks(soft, hard) + late;
            if used >= time_left_ms {
                return (0, moves_made);
            }
            time_left_ms -= used;
            least = least.min(time_left_ms);
            time_left_ms += increment_ms;
        }
        (least, 500)
    }

    /// What Tal does: it finishes the pass it is in, and that takes about 1.7
    /// times the soft limit on average.
    fn usual(soft: u64, hard: u64) -> u64 {
        (soft * 17 / 10).min(hard)
    }

    /// The worst case: every single move runs into the hard limit.
    fn worst(_soft: u64, hard: u64) -> u64 {
        hard
    }

    #[test]
    fn with_an_increment_the_clock_never_gets_near_zero() {
        // For each kind of game, the time that is always left, first in the
        // usual case with answers that are 5 ms late, then when everything
        // goes wrong at once: every move runs into its hard limit, and every
        // answer is late by a fifth of the increment.
        for (start, increment, usually, at_worst) in [
            (8_000, 80, 400, 340),
            (60_000, 600, 1_800, 990),
            (180_000, 2_000, 5_600, 2_700),
            (3_000, 30, 270, 270),
        ] {
            let (least, moves) = play(start, increment, 5, usual);
            assert!(moves == 500 && least >= usually, "{start} + {increment}: {least} ms left");
            let (least, moves) = play(start, increment, increment / 5, worst);
            assert!(moves == 500 && least >= at_worst, "{start} + {increment}, at worst: {least} ms left");
        }
    }

    #[test]
    fn without_an_increment_a_long_game_still_ends_in_time() {
        // Every answer is 5 ms late. Few games last 100 moves by each side.
        for start in [8_000, 60_000, 180_000] {
            let (_, moves) = play(start, 0, 5, usual);
            assert!(moves >= 200, "{start} ms: only {moves} moves");
            let (_, moves) = play(start, 0, 5, worst);
            assert!(moves >= 130, "{start} ms, at worst: only {moves} moves");
        }
    }

    #[test]
    fn forty_moves_are_made_before_the_time_control() {
        for late in [0, 20] {
            let mut time_left_ms: u64 = 60_000;
            for moves_to_go in (1..=40).rev() {
                let clock =
                    Clock { time_left_ms, increment_ms: 0, moves_to_go: Some(moves_to_go), overhead_ms: 20 };
                let (_, hard) = allocate_better(&clock);
                assert!(hard + late < time_left_ms, "lost on time with {moves_to_go} moves to go");
                time_left_ms -= hard + late;
            }
        }
    }
}
