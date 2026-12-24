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
}
