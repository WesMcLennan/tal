//! Makes lines like those of the Lichess evaluations file, and knows the
//! right answer for each one.
//!
//! The real file is far too big for tests (and may not be on this computer at
//! all). So the positions here come from games of random moves. For every
//! line the facts are settled first: which score, how deep, what is wrong
//! with it. From them follow both the line and the right answer. The line has
//! the traps of the real file: shallower analyses around the one that counts,
//! more than one line of play, and castling written as king takes rook.
//!
//! What captures, what castles, who has more pieces and what is on the
//! block-list is worked out here from the text of the FEN and of the move,
//! not with the code that is being tested.

use super::mirrored;
use tal_core::movegen::legal_moves;
use tal_core::position::Position;
use tal_core::types::Move;
use tal_data::blocklist::{position_key, BlockList};
use tal_data::lichess::Reason;
use tal_data::point_of_view::ScoresFrom;
use tal_data::record::{Record, RESULT_UNKNOWN, SOURCE_LICHESS_EVALS};
use tal_data::rng::Rng;

pub struct Sample {
    /// The line, without its line break.
    pub line: String,
    /// The training example it must become, or why it must be dropped.
    pub answer: Result<Record, Reason>,
}

pub struct Samples {
    /// Whose point of view the scores are written from.
    pub scores_from: ScoresFrom,
    /// Positions searched less deeply than this must be dropped.
    pub min_depth: u8,
    /// Write some lines with odd spacing, order and unknown names.
    pub untidy: bool,
    /// Write many analyses with many lines of play each.
    pub long: bool,
    rng: Rng,
    game: Position,
    moves_left: u64,
    /// The pieces and the side to move of the blocked positions, as in a FEN.
    blocked: Vec<String>,
}

/// The positions these tests put on the block-list: the usual starting
/// position, everything that can come from it in one move, and the mirror
/// images of all of these.
fn blocked_positions() -> Vec<Position> {
    let start = Position::startpos();
    let after_one_move = legal_moves(&start).iter().map(|mv| start.play(mv).unwrap()).collect::<Vec<_>>();
    let positions = [vec![start], after_one_move].concat();
    let images = positions.iter().map(|pos| Position::from_fen(&mirrored(&pos.to_fen())).unwrap()).collect();
    [positions, images].concat()
}

pub fn blocklist() -> BlockList {
    BlockList::from_keys(blocked_positions().iter().map(|pos| position_key(pos).unwrap()).collect())
}

/// The first `count` fields of a FEN.
fn fields(fen: &str, count: usize) -> String {
    fen.split(' ').take(count).collect::<Vec<_>>().join(" ")
}

/// What stands on each square of a FEN, from a1 to h8; a blank for nothing.
fn board(fen: &str) -> Vec<char> {
    let mut squares = Vec::new();
    for rank in fields(fen, 1).split('/').rev() {
        for letter in rank.chars() {
            match letter.to_digit(10) {
                Some(empty) => squares.extend(vec![' '; empty as usize]),
                None => squares.push(letter),
            }
        }
    }
    assert_eq!(squares.len(), 64, "{fen}");
    squares
}

/// White's pieces minus Black's, in pawns.
fn lead(squares: &[char]) -> i64 {
    let worth = |letter: char| match letter.to_ascii_lowercase() {
        'p' => 1,
        'n' | 'b' => 3,
        'r' => 5,
        'q' => 9,
        _ => 0,
    };
    squares.iter().map(|&letter| if letter.is_uppercase() { worth(letter) } else { -worth(letter) }).sum()
}

impl Samples {
    pub fn new(seed: u64, scores_from: ScoresFrom) -> Samples {
        Samples {
            scores_from,
            min_depth: 24,
            untidy: false,
            long: false,
            rng: Rng::new(seed),
            game: Position::startpos(),
            moves_left: 0,
            blocked: blocked_positions().iter().map(|pos| fields(&pos.to_fen(), 2)).collect(),
        }
    }

    /// The next position of a game of random moves.
    fn next_position(&mut self) -> Position {
        let legal = legal_moves(&self.game);
        if self.moves_left == 0 || legal.is_empty() {
            self.game = Position::startpos();
            self.moves_left = 20 + self.rng.below(140);
        } else {
            let mv = self.pick(legal.as_slice());
            self.game = self.game.play(mv).unwrap();
            self.moves_left -= 1;
        }
        if legal_moves(&self.game).is_empty() {
            // Checkmate or stalemate: nothing to analyse here.
            self.moves_left = 0;
            return self.next_position();
        }
        self.game.clone()
    }

    fn pick(&mut self, moves: &[Move]) -> Move {
        moves[self.rng.below(moves.len() as u64) as usize]
    }

    /// One time in `n`.
    fn sometimes(&mut self, n: u64) -> bool {
        self.rng.below(n) == 0
    }

    pub fn next_sample(&mut self) -> Sample {
        let pos = self.next_position();
        let mut fen = fields(&pos.to_fen(), 4);
        let squares = board(&fen);
        let legal = legal_moves(&pos);
        let best = self.pick(legal.as_slice());
        let uci = best.to_uci();

        // What kind of move is it? Read off the board, not asked of the code.
        let square = |text: &str| {
            let text = text.as_bytes();
            usize::from(text[0] - b'a') + 8 * usize::from(text[1] - b'1')
        };
        let (from, to) = (square(&uci[0..2]), square(&uci[2..4]));
        let changes_file = from % 8 != to % 8;
        let is_pawn = squares[from].eq_ignore_ascii_case(&'p');
        let is_king = squares[from].eq_ignore_ascii_case(&'k');
        let captures = squares[to] != ' ' || (is_pawn && changes_file);
        let promotes = is_pawn && matches!(to / 8, 0 | 7);
        let castles = is_king && (from % 8).abs_diff(to % 8) == 2;
        let mut first_move = uci.clone();
        if castles {
            // The king moves onto its rook, which stands in the corner.
            first_move = format!("{}{}{}", &uci[0..2], if to > from { 'h' } else { 'a' }, &uci[1..2]);
        }

        // The score, from White's point of view. Mostly good for the side with
        // more pieces, but not always.
        let mut white = lead(&squares) * 90 + self.rng.below(121) as i64 - 60;
        if self.sometimes(40) {
            white = -white;
        }
        if self.sometimes(100) {
            white = if self.sometimes(2) { 2_000 } else { -2_000 };
        }
        let black_to_move = fen.contains(" b ");
        let written = |white: i64| match self.scores_from {
            ScoresFrom::Mover if black_to_move => -white,
            _ => white,
        };
        let is_mate = self.rng.below(20) == 0;
        let score = if is_mate {
            format!("\"mate\":{}", written(if white < 0 { -4 } else { 4 }))
        } else {
            format!("\"cp\":{}", written(white))
        };

        // Things that are wrong with a few of the lines.
        let depth = if self.sometimes(5) { self.rng.below(24) } else { 24 + self.rng.below(40) };
        let senseless_move = self.sometimes(300);
        if senseless_move {
            first_move = ["", "a1a1", "Nf3", "e2e4e6", "e9e8"][self.rng.below(5) as usize].to_string();
        }
        let illegal_position = self.sometimes(300);
        if illegal_position {
            // Without a king of its own nobody can play. The blank square it
            // leaves is written as an extra 1.
            fen = fen.replacen(if self.sometimes(2) { 'k' } else { 'K' }, "1", 1);
        }

        let moves = self.line_of_play(&pos, best, first_move);
        let line = self.write(&fen, depth, &score, &moves);
        let (line, unreadable) = if self.sometimes(400) { (self.damage(&line), true) } else { (line, false) };

        // The rules in their order, applied to the facts.
        let blocked = self.blocked.contains(&fields(&fen, 2));
        let answer = if unreadable {
            Err(Reason::Unreadable)
        } else if illegal_position {
            Err(Reason::IllegalPosition)
        } else if is_mate {
            Err(Reason::Mate)
        } else if !(-2_000..=2_000).contains(&white) {
            Err(Reason::TooOneSided)
        } else if pos.in_check() {
            Err(Reason::InCheck)
        } else if senseless_move {
            Err(Reason::UnknownFirstMove)
        } else if captures || promotes {
            Err(Reason::CaptureOrPromotion)
        } else if depth < u64::from(self.min_depth) {
            Err(Reason::TooShallow)
        } else if blocked {
            Err(Reason::Blocked)
        } else {
            let mover = if black_to_move { -white } else { white };
            let mut record =
                Record::from_position(&pos, mover as i32, RESULT_UNKNOWN, depth as u8, SOURCE_LICHESS_EVALS).unwrap();
            record.fullmove = 0;
            Ok(record)
        };
        Sample { line, answer }
    }

    /// Ten moves, the first one as given.
    fn line_of_play(&mut self, pos: &Position, best: Move, first_move: String) -> String {
        let mut moves = first_move;
        let mut pos = pos.play(best).unwrap();
        for _ in 0..9 {
            let legal = legal_moves(&pos);
            if legal.is_empty() {
                break;
            }
            let mv = self.pick(legal.as_slice());
            moves.push(' ');
            moves.push_str(&mv.to_uci());
            pos = pos.play(mv).unwrap();
        }
        moves
    }

    /// The line itself. The given score, depth and moves are the ones that
    /// count. Everything else in the line is there to mislead.
    fn write(&mut self, fen: &str, depth: u64, score: &str, moves: &str) -> String {
        let untidy = self.untidy && self.sometimes(4);
        let knodes = 1_000 + self.rng.below(1_000_000);
        let (analyses, lines_of_play) = if self.long { (5, 4) } else { (1, 0) };

        let mut pvs = vec![(score.to_string(), moves.to_string())];
        let more = if self.sometimes(10) { 2 } else { lines_of_play };
        for _ in 0..more {
            pvs.push(self.misleading_line(moves));
        }
        let mut evals = vec![self.write_analysis(&pvs, knodes, depth, untidy)];
        for _ in 0..self.rng.below(2 * analyses + 1) {
            // Less deep, or just as deep but with fewer positions looked at.
            let (other_depth, other_knodes) = if depth == 0 || self.sometimes(3) {
                (depth, self.rng.below(knodes))
            } else {
                (self.rng.below(depth), self.rng.below(100_000_000))
            };
            let mut pvs = vec![self.misleading_line(moves)];
            for _ in 0..lines_of_play {
                pvs.push(self.misleading_line(moves));
            }
            let other = self.write_analysis(&pvs, other_knodes, other_depth, untidy);
            let place = self.rng.below(evals.len() as u64 + 1) as usize;
            evals.insert(place, other);
        }
        let evals = format!("[{}]", evals.join(","));
        self.write_object(vec![("fen", format!("\"{fen}\"")), ("evals", evals)], untidy)
    }

    fn misleading_line(&mut self, moves: &str) -> (String, String) {
        let score = match self.rng.below(3) {
            0 => format!("\"mate\":{}", self.rng.below(20) as i64 - 10),
            _ => format!("\"cp\":{}", self.rng.below(9_000) as i64 - 4_500),
        };
        // The same moves in reverse: most likely nonsense as a first move.
        let moves = moves.split(' ').rev().collect::<Vec<_>>().join(" ");
        (score, moves)
    }

    fn write_analysis(&mut self, pvs: &[(String, String)], knodes: u64, depth: u64, untidy: bool) -> String {
        let pvs: Vec<String> = pvs
            .iter()
            .map(|(score, moves)| {
                let (name, value) = score.split_once(':').unwrap();
                let name = name.trim_matches('"').to_string();
                self.write_object(vec![(&name, value.to_string()), ("line", format!("\"{moves}\""))], untidy)
            })
            .collect();
        self.write_object(
            vec![("pvs", format!("[{}]", pvs.join(","))), ("knodes", knodes.to_string()), ("depth", depth.to_string())],
            untidy,
        )
    }

    /// `{"name":value,...}`, tidy as in the real file or not.
    fn write_object(&mut self, mut fields: Vec<(&str, String)>, untidy: bool) -> String {
        let mut blank = "";
        if untidy {
            let extra = ["null", "[1,{\"depth\":99}]", "{\"fen\":\"8/8\",\"cp\":1}", "\"}]\\\"\"", "-1.5e3", "true"];
            fields.push(("extra", extra[self.rng.below(extra.len() as u64) as usize].to_string()));
            self.rng.shuffle(&mut fields);
            blank = ["", " ", "\t", "  "][self.rng.below(4) as usize];
        }
        let fields: Vec<String> =
            fields.iter().map(|(name, value)| format!("{blank}\"{name}\"{blank}:{blank}{value}")).collect();
        format!("{{{}{blank}}}", fields.join(","))
    }

    /// Makes a line unreadable.
    fn damage(&mut self, line: &str) -> String {
        match self.rng.below(5) {
            0 => String::new(),
            1 => line[..self.rng.below(line.len() as u64) as usize].to_string(),
            2 => line.replacen("\"fen\"", "\"nef\"", 1),
            3 => line.replace("\"depth\"", "\"height\""),
            _ => format!("{line}}}"),
        }
    }
}
