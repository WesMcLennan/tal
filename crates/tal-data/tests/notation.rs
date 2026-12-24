//! Test 12 of `docs/phase2-design.md`: known games must replay to known
//! positions, and ambiguous or illegal moves must be errors.
//!
//! Two sources of "known", neither of them our own code:
//!
//! * famous games. Their final positions were worked out by Stockfish from
//!   the same moves typed in by hand as coordinates ("e2e4");
//! * every game in `results/`. Another program (fastchess) refereed those
//!   games, wrote them down, and noted how many moves each had and how it
//!   ended. Our reader has to come to the same conclusions.

use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};

use tal_core::game::{Game, GameStatus};
use tal_core::types::Color;
use tal_data::pgn::{Outcome, PgnReader, Played};
use tal_data::san::move_to_san;

fn replay(text: &str) -> Result<Played, String> {
    let mut reader = PgnReader::new(text.as_bytes());
    reader.next_game()?.expect("there is a game").replay()
}

/// Four games that between them contain castling on both sides, captures,
/// checks, mates, en passant, a promotion to a knight, and hints like "Nge7".
const FAMOUS: [(&str, &str, &str); 4] = [
    (
        "Morphy against Duke Karl and Count Isouard, Paris 1858",
        "1. e4 e5 2. Nf3 d6 3. d4 Bg4 4. dxe5 Bxf3 5. Qxf3 dxe5 6. Bc4 Nf6 7. Qb3 Qe7 8. Nc3 c6 9. Bg5 b5 \
         10. Nxb5 cxb5 11. Bxb5+ Nbd7 12. O-O-O Rd8 13. Rxd7 Rxd7 14. Rd1 Qe6 15. Bxd7+ Nxd7 16. Qb8+ Nxb8 \
         17. Rd8# 1-0",
        "1n1Rkb1r/p4ppp/4q3/4p1B1/4P3/8/PPP2PPP/2K5 b k - 1 17",
    ),
    (
        "Anderssen against Kieseritzky, London 1851, with every kind of clutter",
        "1.e4 e5 2.f4 {the King's Gambit} exf4 3.Bc4 Qh4+?! 4.Kf1 b5?! (4...Nf6 5.Nf3 (5. Nc3 {:-)}) 5... Qh6) \
         5.Bxb5 Nf6 6.Nf3 Qh6 7.d3 Nh5 8.Nh4 Qg5 9.Nf5 c6 10.g4 $5 Nf6 11.Rg1!! cxb5? 12.h4! Qg6 13.h5 Qg5 \
         14.Qf3 Ng8 15.Bxf4 Qf6 ; (a side line never opened\n16.Nc3 Bc5 17.Nd5 Qxb2 18.Bd6!? Bxg1 19.e5 Qxa1+ \
         20.Ke2 Na6 21.Nxg7+ Kd8 22.Qf6+!! Nxf6 23.Be7# 1-0",
        "r1bk3r/p2pBpNp/n4n2/1p1NP2P/6P1/3P4/P1P1K3/q5b1 b - - 1 23",
    ),
    (
        "the Lasker trap, with a pawn that becomes a knight",
        "1. d4 d5 2. c4 e5 3. dxe5 d4 4. e3 Bb4+ 5. Bd2 dxe3 6. Bxb4 exf2+ 7. Ke2 fxg1=N+ 8. Ke1 Qh4+ *",
        "rnb1k1nr/ppp2ppp/8/4P3/1BP4q/8/PP4PP/RN1QKBnR w kq - 2 9",
    ),
    (
        "Gundersen against Faul, Melbourne 1928, mate by en passant",
        "1. e4 e6 2. d4 d5 3. e5 c5 4. c3 cxd4 5. cxd4 Bb4+ 6. Nc3 Nc6 7. Nf3 Nge7 8. Bd3 0-0 9. Bxh7+ Kxh7 \
         10. Ng5+ Kg6 11. h4 Nxd4 12. Qg4 f5 13. h5+ Kh6 14. Nxe6+ g5 15. hxg6# 1-0",
        "r1bq1r2/pp2n3/4N1Pk/3pPp2/1b1n2Q1/2N5/PP3PP1/R1B1K2R b KQ - 0 15",
    ),
];

#[test]
fn famous_games_end_in_the_known_position() {
    for (name, text, last) in FAMOUS {
        let played = replay(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(played.positions.last().unwrap().to_fen(), last, "{name}");
    }
}

#[test]
fn a_changed_move_does_not_go_unnoticed() {
    // The Morphy game with one move altered each time. Every version must
    // fail, with a message naming the move.
    let good = FAMOUS[0].1;
    for (from, to, clue) in [
        ("Nf3 d6", "Nd2 d6", "'Nd2' fits no legal move"),     // the knight cannot get there
        ("Nbd7 12.", "Nd7 12.", "ambiguous"),                 // two knights can
        ("cxb5 11.", "axb5 11.", "'axb5' fits no legal move"), // that pawn never moved
        ("Bxb5+", "Bb5+", "without an 'x'"),                  // it does capture
        ("Rd1 Qe6", "Rd1 Qxe6", "nothing to capture"),        // it does not capture
        ("13. Rxd7 Rxd7 ", "", "numbered 14"),                // two moves are missing
        ("Qb8+ Nxb8", "Qb8+ Kd7", "'Kd7' fits no legal move"), // still in check there
    ] {
        assert!(good.contains(from), "test mistake: '{from}' is not in the game");
        let problem = replay(&good.replacen(from, to, 1)).expect_err(to);
        assert!(problem.contains(clue), "'{to}' gave: {problem}");
    }
}

/// `results/*/games.pgn`, in a fixed order.
fn saved_games() -> Vec<PathBuf> {
    let results = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../results");
    let mut files: Vec<PathBuf> = fs::read_dir(&results)
        .expect("the results folder is part of the repository")
        .map(|entry| entry.unwrap().path().join("games.pgn"))
        .filter(|path| path.exists())
        .collect();
    files.sort();
    files
}

#[test]
fn saved_match_games_agree_with_the_referee() {
    let (mut games, mut moves, mut ends_checked) = (0, 0, 0);
    for path in saved_games() {
        let mut reader = PgnReader::new(BufReader::new(File::open(&path).unwrap()));
        while let Some(text) = reader.next_game().unwrap_or_else(|e| panic!("{}: {e}", path.display())) {
            let place = text.blame(&path.display().to_string());
            let played = text.replay().unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            games += 1;
            moves += played.moves.len();

            // The referee counted the moves.
            let count: usize = text.tag("PlyCount").unwrap().expect("a move count").parse().unwrap();
            assert_eq!(played.moves.len(), count, "{place}");

            // Our own spelling of every move is the referee's, letter for
            // letter. This checks the hints, captures and check marks.
            for ((pos, mv), written) in played.positions.iter().zip(&played.moves).zip(text.move_texts()) {
                assert_eq!(move_to_san(pos, *mv).unwrap(), written, "{place}, in {}", pos.to_fen());
            }

            // The referee wrote down why the game ended.
            let mut game = Game::new(played.positions[0]);
            for mv in &played.moves {
                assert!(game.play(*mv), "{place}");
            }
            let last_words = text.comments.last().expect("a last comment").text.clone();
            let expected = if last_words.ends_with("White mates") {
                Some((GameStatus::Checkmate { winner: Color::White }, Outcome::WhiteWins))
            } else if last_words.ends_with("Black mates") {
                Some((GameStatus::Checkmate { winner: Color::Black }, Outcome::BlackWins))
            } else if last_words.ends_with("Draw by 3-fold repetition") {
                Some((GameStatus::DrawRepetition, Outcome::Draw))
            } else if last_words.ends_with("Draw by insufficient mating material") {
                Some((GameStatus::DrawInsufficientMaterial, Outcome::Draw))
            } else {
                None // Lost on time, for example: nothing to see on the board.
            };
            if let Some((status, outcome)) = expected {
                assert_eq!(game.status(), status, "{place}");
                assert_eq!(text.outcome, outcome, "{place}");
                ends_checked += 1;
            }
        }
    }
    assert!(games >= 800, "only {games} saved games were found");
    assert!(moves > 40_000, "only {moves} moves were checked");
    assert!(ends_checked >= 700, "only {ends_checked} endings could be checked");
}
