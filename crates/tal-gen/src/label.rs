//! The label engine: another program's score for every saved position.
//!
//! The score attached to a training position is called its "label". Normally
//! it is the score Tal's own search gave. With `--label-engine stockfish`
//! that program scores each saved position again, and its score is stored
//! instead. The games stay the same: the label engine never chooses a move.
//! Training a network on another engine's scores is called "supervised
//! learning": the answers come from a teacher.
//!
//! It runs as a separate program, started by this one (a "child process").
//! We talk to it the way a chess app does, in a text language called UCI
//! (Universal Chess Interface): write it a line, read the lines it answers.
//! Nothing of it is copied into Tal.
//!
//! | We write | It answers |
//! |---|---|
//! | `uci` | its name, the options it has, then `uciok` |
//! | `setoption name Threads value 1` and `setoption name Hash value 16` | nothing |
//! | `isready` | `readyok` |
//! | before each game: `ucinewgame`, then `isready` | `readyok` |
//! | for each position: `position fen ...`, then `go depth 8` | `info ...` lines, then `bestmove ...` |
//!
//! `tal-exam` has the same conversation with the engine that judges Tal's moves.
//! There every position is a "game" of its own (`score_alone`).
//!
//! No other option is ever set. In particular none of those that make an
//! engine play worse on purpose: a teacher should do its best.
//!
//! # Which answers are used
//!
//! The rules for Tal's own scores (`game.rs`) are there because of what a
//! score means, so they hold for the label engine's too. A position is dropped
//! if the engine sees a forced checkmate, if its score is beyond the limit, or
//! if its best move takes a piece or promotes a pawn.
//!
//! # The 50-move counter is always sent as 0
//!
//! A game is drawn after 50 moves by each side without a capture or a pawn
//! move, and a position carries a counter for that. Stockfish lowers its scores
//! as the counter rises, because a draw comes nearer. Tal's network cannot see
//! the counter. To it, the same board would have a different right answer every
//! time. So the training scores are asked for with the counter at 0. (Tal's
//! search knows the 50-move rule by itself.) Batches made before the evening of
//! 24 December 2026 were scored with the real counter; the line
//! `label_half_move_counter` in a batch's manifest says which rule was used.
//!
//! # The same scores every time
//!
//! An engine remembers what it has searched, so its score for a position
//! also depends on what it was asked before. Three things keep the scores
//! repeatable: it uses one thread, it is told to forget everything before
//! each game (`ucinewgame`), and the positions of a game are always sent in
//! the order they were played.
//!
//! # When something is wrong
//!
//! Wrong labels would spoil the training without anyone noticing. So the run
//! stops as soon as the engine dies, falls silent, talks without end, answers
//! with something we do not understand, searches less deeply than asked, or
//! suggests a move that is illegal in the position we asked about (which
//! would mean that it is looking at a different one).

use std::io::{self, BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use tal_core::movegen::parse_uci_move;
use tal_core::position::Position;
use tal_core::search::Score;
use tal_core::types::Move;

use crate::args::LabelSettings;
use crate::game::{changes_material, within_score_limit, Candidate, DropReason};

/// The label engine always uses one thread, because with more than one its
/// answers change from run to run.
pub const LABEL_THREADS: u32 = 1;

/// Its memory, in megabytes. Short searches need very little.
pub const LABEL_HASH_MB: u32 = 16;

/// An engine that has said this many lines without coming to the point never
/// will. Real ones need a few dozen.
const MOST_LINES: u32 = 100_000;

/// While waiting for the engine, look up this often and count the time. See
/// `LabelEngine::hear` for why it is counted and not read from the clock.
const LOOK_UP_EVERY: Duration = Duration::from_millis(100);

/// A running label engine.
pub struct LabelEngine {
    /// What the user called it, for messages.
    program: String,
    depth: u8,
    patience: Duration,
    /// The line in which it gave its name, for example `id name Stockfish 19`.
    name_line: String,
    child: Child,
    to_engine: ChildStdin,
    from_engine: Receiver<io::Result<String>>,
    /// How many lines it has said since we last said something.
    lines_heard: u32,
    /// The last thing it said. If it dies, this may explain why.
    last_words: String,
}

impl LabelEngine {
    /// Starts the program, asks for its name and sets its two options.
    pub fn start(settings: &LabelSettings) -> Result<LabelEngine, String> {
        let program = settings.program.clone();
        let mut child = Command::new(&program)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot start the engine '{program}': {e}"))?;
        let (Some(to_engine), Some(answers)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(format!("cannot talk to the engine '{program}'"));
        };
        let from_engine = listen(answers)?;
        let mut engine = LabelEngine {
            program,
            depth: settings.depth,
            patience: Duration::from_secs(settings.timeout_seconds),
            name_line: String::new(),
            child,
            to_engine,
            from_engine,
            lines_heard: 0,
            last_words: String::new(),
        };
        engine.introduce()?;
        Ok(engine)
    }

    /// The line in which the engine gave its name.
    pub fn name_line(&self) -> &str {
        &self.name_line
    }

    /// Replaces the scores and depths of one game's positions with the label
    /// engine's. `candidates` must be in the order they were played. The
    /// reason for every position that is dropped is added to `dropped`.
    pub fn relabel(
        &mut self,
        candidates: &[Candidate],
        dropped: &mut Vec<DropReason>,
    ) -> Result<Vec<Candidate>, String> {
        self.forget()?;
        let mut kept = Vec::with_capacity(candidates.len());
        for candidate in candidates {
            let (score, best_move) = self.ask_about(&candidate.pos, &fen_with_counter_at_0(&candidate.pos))?;
            match usable_score(score, best_move) {
                Ok(score) => kept.push(Candidate { pos: candidate.pos, score, depth: self.depth }),
                Err(reason) => dropped.push(reason),
            }
        }
        Ok(kept)
    }

    /// The engine's score for one position, from the point of view of the side
    /// to move. It has to forget everything first, so the score does not depend
    /// on what it was asked before. There must be a legal move: an engine cannot
    /// say anything useful about a game that is over.
    ///
    /// Here the engine is a judge of moves and not a teacher, so it is told the
    /// position exactly as it is, with the real 50-move counter.
    pub fn score_alone(&mut self, pos: &Position) -> Result<Score, String> {
        self.forget()?;
        Ok(self.ask_about(pos, &pos.to_fen())?.0)
    }

    /// Makes the engine forget everything it has been asked so far.
    fn forget(&mut self) -> Result<(), String> {
        self.say("ucinewgame")?;
        self.wait_until_ready()
    }

    /// The opening of the conversation.
    fn introduce(&mut self) -> Result<(), String> {
        self.say("uci")?;
        let mut options = Vec::new();
        loop {
            // Engines may greet us and list whatever they like here, so only
            // the lines we need are looked at.
            let line = self.hear()?;
            if line == "uciok" {
                break;
            } else if line.starts_with("id name ") {
                self.name_line = line;
            } else if let Some(option) = line.strip_prefix("option name ") {
                // For example "option name Hash type spin default 16 min 1".
                let name = option.split(" type ").next().unwrap_or(option);
                options.push(name.to_string());
            }
        }
        if self.name_line.is_empty() {
            return Err(self.problem("it did not say its name ('id name ...')"));
        }
        for (option, value) in [("Threads", LABEL_THREADS), ("Hash", LABEL_HASH_MB)] {
            if !options.iter().any(|offered| offered == option) {
                return Err(self.problem(&format!(
                    "it has no option '{option}', so its scores cannot be made repeatable"
                )));
            }
            self.say(&format!("setoption name {option} value {value}"))?;
        }
        self.wait_until_ready()
    }

    /// Waits until the engine has dealt with everything said so far.
    fn wait_until_ready(&mut self) -> Result<(), String> {
        self.say("isready")?;
        loop {
            let line = self.hear()?;
            if line == "readyok" {
                return Ok(());
            }
            if !is_harmless(&line) {
                return Err(self.unexpected(&line, "readyok"));
            }
        }
    }

    /// The engine's score for one position and its best move there. The score
    /// is from the point of view of the side to move. That is how UCI scores
    /// are always given, and also how training records store them, so nothing
    /// is turned round. `fen` is the text that is sent: `pos`, with the 50-move
    /// counter that the engine shall believe in.
    fn ask_about(&mut self, pos: &Position, fen: &str) -> Result<(Score, Move), String> {
        self.ask(pos, fen).map_err(|problem| format!("{problem} (asked about {fen})"))
    }

    fn ask(&mut self, pos: &Position, fen: &str) -> Result<(Score, Move), String> {
        self.say(&format!("position fen {fen}"))?;
        self.say(&format!("go depth {}", self.depth))?;
        let mut last_score = None;
        let best_move = loop {
            let line = self.hear()?;
            if let Some(answer) = line.strip_prefix("bestmove") {
                break answer.split_whitespace().next().unwrap_or("").to_string();
            }
            if !is_harmless(&line) {
                return Err(self.unexpected(&line, "info or bestmove"));
            }
            if let Some(found) = read_info(&line).map_err(|what| self.problem(&what))? {
                last_score = Some(found);
            }
        };
        let Some(mv) = parse_uci_move(pos, &best_move) else {
            return Err(self.problem(&format!(
                "its best move '{best_move}' is not legal, so it is not looking at the position it was given"
            )));
        };
        match last_score {
            // A mate score may come early: some engines stop once they have
            // found one. The position is dropped anyway.
            Some((_, Score::Mate(moves))) => Ok((Score::Mate(moves), mv)),
            Some((depth, score)) if depth == u32::from(self.depth) => Ok((score, mv)),
            Some((depth, _)) => {
                Err(self.problem(&format!("its last score was for depth {depth}, not depth {}", self.depth)))
            }
            None => Err(self.problem("it chose a move without giving a score")),
        }
    }

    /// Sends one line to the engine.
    fn say(&mut self, line: &str) -> Result<(), String> {
        self.lines_heard = 0;
        let sent = writeln!(self.to_engine, "{line}").and_then(|()| self.to_engine.flush());
        match sent {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Err(self.gone()),
            Err(e) => Err(self.problem(&format!("cannot write to it: {e}"))),
        }
    }

    /// Waits for the engine's next line. Spaces around it are removed.
    ///
    /// Our patience is counted in many short waits. One long wait would go by
    /// the clock, and the clock does not stop when the whole run is paused
    /// (with Ctrl-Z, or with `kill -STOP` to free the computer for a match).
    /// After an hour's pause it would look as if the engine had been silent
    /// for an hour. Counted this way, a pause costs one short wait at most.
    fn hear(&mut self) -> Result<String, String> {
        self.lines_heard += 1;
        if self.lines_heard > MOST_LINES {
            return Err(self.problem(&format!("it said {MOST_LINES} lines without coming to the point")));
        }
        let mut waited = Duration::ZERO;
        while waited < self.patience {
            match self.from_engine.recv_timeout(LOOK_UP_EVERY) {
                Ok(Ok(line)) => return Ok(self.remember(&line)),
                Ok(Err(e)) => return Err(self.problem(&format!("cannot read its answer: {e}"))),
                Err(RecvTimeoutError::Disconnected) => return Err(self.gone()),
                Err(RecvTimeoutError::Timeout) => waited += LOOK_UP_EVERY,
            }
        }
        Err(self.problem(&format!(
            "it has said nothing for {} seconds. Is it a UCI chess engine?",
            self.patience.as_secs()
        )))
    }

    /// Keeps a line in case it turns out to be the engine's last words.
    /// Returns it without the spaces around it.
    fn remember(&mut self, line: &str) -> String {
        let line = line.trim().to_string();
        if !line.is_empty() {
            self.last_words = line.clone();
        }
        line
    }

    /// The message for an engine that is no longer there.
    fn gone(&mut self) -> String {
        // It has closed the connection. Make sure it has really stopped, so
        // that waiting for it cannot take for ever.
        let _ = self.child.kill();
        let how = match self.child.wait() {
            Ok(status) => status.to_string(),
            Err(e) => e.to_string(),
        };
        // It may have said something that nobody has read yet.
        for _ in 0..MOST_LINES {
            let Ok(Ok(line)) = self.from_engine.recv_timeout(Duration::from_secs(1)) else { break };
            self.remember(&line);
        }
        self.problem(&format!("it stopped running ({how}). The last thing it said was '{}'", self.last_words))
    }

    fn unexpected(&self, line: &str, wanted: &str) -> String {
        self.problem(&format!("it said '{line}' where {wanted} was expected"))
    }

    fn problem(&self, what: &str) -> String {
        format!("the engine '{}' failed: {what}", self.program)
    }
}

impl Drop for LabelEngine {
    /// Runs when we are finished with the engine, also after an error. It has
    /// nothing to save, so it is simply stopped. `wait` tidies up after it.
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The position as text (FEN), with its 50-move counter set to 0. In a FEN the
/// counter is the fifth of six parts. Everything else stays as it is.
fn fen_with_counter_at_0(pos: &Position) -> String {
    let fen = pos.to_fen();
    let mut parts: Vec<&str> = fen.split(' ').collect();
    parts[4] = "0";
    parts.join(" ")
}

/// The label engine's score in centipawns, if the position may be saved with
/// it. Otherwise the reason why not. The rules are checked in the order of
/// `DropReason::ALL`, and only the first one broken is counted.
fn usable_score(score: Score, best_move: Move) -> Result<i32, DropReason> {
    let Score::Centipawns(cp) = score else {
        return Err(DropReason::LabelMateScore);
    };
    if !within_score_limit(cp) {
        return Err(DropReason::LabelScoreBeyondLimit);
    }
    if changes_material(best_move) {
        return Err(DropReason::LabelCaptureOrPromotion);
    }
    Ok(cp)
}

/// Reads the engine's answers on a thread of their own and passes them on.
///
/// Reading a line means waiting until there is one, however long that takes.
/// With a thread in between, the one who is waiting can give up. At most
/// 1,000 lines are kept waiting, so an engine that never stops talking cannot
/// fill up the computer's memory.
fn listen(answers: ChildStdout) -> Result<Receiver<io::Result<String>>, String> {
    let (sender, receiver) = mpsc::sync_channel(1_000);
    thread::Builder::new()
        .name(String::from("label-engine-reader"))
        .spawn(move || {
            for line in BufReader::new(answers).lines() {
                let failed = line.is_err();
                if sender.send(line).is_err() || failed {
                    return;
                }
            }
        })
        .map_err(|e| format!("cannot start a thread to listen to the label engine: {e}"))?;
    Ok(receiver)
}

/// Lines an engine may send at any time: empty ones, and `info`.
fn is_harmless(line: &str) -> bool {
    line.is_empty() || line == "info" || line.starts_with("info ")
}

/// Finds the depth and the score in an `info` line, for example
///
/// `info depth 8 seldepth 12 multipv 1 score cp -546 nodes 2043 pv e8e7 e1e2`
///
/// (depth 8, 546 centipawns bad for the side to move). `None` means that the
/// line has no score we want: it is free text or a progress report, it is
/// about a second-best line of play (`multipv 2`), or the score is only a
/// limit, "at least this" or "at most this" (`lowerbound`, `upperbound`).
fn read_info(line: &str) -> Result<Option<(u32, Score)>, String> {
    let mut depth = None;
    let mut score = None;
    let mut wanted = true;
    let mut words = line.split_whitespace();
    while let Some(word) = words.next() {
        match word {
            // After these, the rest of the line is free text, or moves.
            "string" | "pv" => break,
            "depth" => depth = Some(number(words.next(), line)?),
            "multipv" => wanted &= number::<u32>(words.next(), line)? == 1,
            "lowerbound" | "upperbound" => wanted = false,
            "score" => {
                let kind = words.next();
                let value = number(words.next(), line)?;
                score = match kind {
                    Some("cp") => Some(Score::Centipawns(value)),
                    Some("mate") => Some(Score::Mate(value)),
                    _ => return Err(format!("cannot understand the score in '{line}'")),
                };
            }
            _ => {}
        }
    }
    match (depth, score) {
        (Some(depth), Some(score)) if wanted => Ok(Some((depth, score))),
        (None, Some(_)) if wanted => Err(format!("there is a score without a depth in '{line}'")),
        _ => Ok(None),
    }
}

fn number<T: std::str::FromStr>(word: Option<&str>, line: &str) -> Result<T, String> {
    word.and_then(|text| text.parse().ok()).ok_or_else(|| format!("a number is missing or unreadable in '{line}'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // The conversation with a running engine is tested in
    // tests/program/label_engine.rs. Here: reading a single line, deciding
    // what to do with the answer, and the text of the question.

    #[test]
    fn only_the_counter_is_set_to_0() {
        for (fen, sent) in [
            ("r3k2r/8/8/3pP3/8/8/8/R3K2R w KQkq d6 0 9", "r3k2r/8/8/3pP3/8/8/8/R3K2R w KQkq d6 0 9"),
            ("8/5k2/8/8/8/2R5/5K2/8 b - - 87 131", "8/5k2/8/8/8/2R5/5K2/8 b - - 0 131"),
            ("r3k2r/8/8/8/8/8/8/R3K2R w Kq - 9 40", "r3k2r/8/8/8/8/8/8/R3K2R w Kq - 0 40"),
        ] {
            assert_eq!(fen_with_counter_at_0(&Position::from_fen(fen).unwrap()), sent);
        }
    }

    #[test]
    fn an_answer_is_used_only_if_all_three_rules_allow_it() {
        // White can castle, capture a rook, capture en passant, or promote on
        // b8 (with or without a capture).
        let fen = "r3k2r/1P4pp/8/3pP3/8/8/6PP/R3K2R w KQkq d6 0 9";
        let pos = Position::from_fen(fen).unwrap();
        let answer = |score, mv| usable_score(score, parse_uci_move(&pos, mv).expect("a legal move"));
        let cp = Score::Centipawns;
        for quiet in ["h2h3", "a1d1", "e1g1", "e1c1"] {
            assert_eq!(answer(cp(-31), quiet), Ok(-31), "{quiet}");
        }
        for loud in ["a1a8", "e5d6", "b7b8q", "b7b8n", "b7a8q"] {
            assert_eq!(answer(cp(-31), loud), Err(DropReason::LabelCaptureOrPromotion), "{loud}");
        }
        for (score, usable) in [(2_000, true), (-2_000, true), (2_001, false), (-2_001, false)] {
            assert_eq!(answer(cp(score), "h2h3").is_ok(), usable, "{score}");
        }
        // Only the first rule broken counts.
        assert_eq!(answer(Score::Mate(-3), "h2h3"), Err(DropReason::LabelMateScore));
        assert_eq!(answer(Score::Mate(3), "a1a8"), Err(DropReason::LabelMateScore));
        assert_eq!(answer(cp(2_001), "a1a8"), Err(DropReason::LabelScoreBeyondLimit));
    }

    #[test]
    fn scores_are_read_from_real_stockfish_lines() {
        let line = "info depth 8 seldepth 12 multipv 1 score cp -546 nodes 2043 nps 681000 hashfull 0 \
                    tbhits 0 time 3 pv e8e7 e1e2 e7f8 e2e3";
        assert_eq!(read_info(line), Ok(Some((8, Score::Centipawns(-546)))));
        let line = "info depth 1 seldepth 3 multipv 1 score mate 1 nodes 31 nps 31000 hashfull 0 tbhits 0 \
                    time 1 pv d8h4";
        assert_eq!(read_info(line), Ok(Some((1, Score::Mate(1)))));
        assert_eq!(read_info("info depth 4 score mate -2 nodes 9"), Ok(Some((4, Score::Mate(-2)))));
        // Without "multipv" there is only one line of play, so it counts.
        assert_eq!(read_info("info score cp 31 depth 9"), Ok(Some((9, Score::Centipawns(31)))));
        // Win, draw and loss chances may follow the score.
        let line = "info depth 8 multipv 1 score cp 20 wdl 90 850 60 nodes 5 pv e2e4";
        assert_eq!(read_info(line), Ok(Some((8, Score::Centipawns(20)))));
    }

    #[test]
    fn lines_without_a_usable_score_are_passed_over() {
        for line in [
            "info string NNUE evaluation using nn-1a298aa575a0.nnue (109MiB, (86896, 1024, 32, 32, 1))",
            "info string a remark that mentions depth 9 and score cp 100",
            "info depth 12 currmove e2e4 currmovenumber 1",
            "info nodes 100000 nps 500000",
            "info depth 9 multipv 2 score cp 50 pv d2d4",
            "info depth 9 multipv 1 score cp 50 lowerbound nodes 5",
            "info depth 9 score cp 50 upperbound",
            "info depth 9 pv score cp 50",
            "info",
        ] {
            assert_eq!(read_info(line), Ok(None), "{line}");
        }
    }

    #[test]
    fn garbled_lines_are_errors() {
        for line in [
            "info depth nine score cp 50",
            "info depth",
            "info depth 9 score",
            "info depth 9 score cp",
            "info depth 9 score cp fifty",
            "info depth 9 score points 50",
            "info depth 9 score cp 99999999999",
            "info depth 9 multipv x score cp 50",
            "info score cp 50 nodes 100",
        ] {
            assert!(read_info(line).is_err(), "{line}");
        }
    }
}
