//! Tests for the search techniques added after version 0.1.0: null-move
//! pruning, late-move reductions, reverse futility pruning, aspiration
//! windows and static exchange evaluation, and then skipping hopeless moves
//! and the better history table. (The better clock is tested in `search.rs`,
//! with a clock made for the purpose.)
//!
//! All of them make the search faster by skipping or shortening work. The
//! danger is always the same: skipping something that mattered. So most of
//! these tests check that, whatever is switched on, Tal still finds moves
//! that are clearly best, still reports checkmates truthfully, and still
//! respects the draw rules.
//!
//! A note on depths: the search only notices a checkmate at a position it
//! looks at with at least one ply left, so a mate in N needs depth 2N.

use tal_core::eval::PstEval;
use tal_core::game::{Game, GameStatus};
use tal_core::movegen::legal_moves;
use tal_core::position::Position;
use tal_core::search::{Features, Limits, Score, SearchControl, SearchResult, Searcher};
use tal_core::types::PieceType;

/// A control that never stops the search: these tests use depth limits only.
struct NeverStop;

impl SearchControl for NeverStop {
    fn elapsed_ms(&self) -> u64 {
        0
    }
    fn stop_requested(&self) -> bool {
        false
    }
}

fn read(fen: &str) -> Position {
    Position::from_fen(fen).unwrap_or_else(|problem| panic!("{fen}: {problem}"))
}

fn new_searcher(features: Features) -> Searcher<PstEval> {
    let mut searcher = Searcher::new(PstEval::new(), 4);
    searcher.features = features;
    searcher
}

/// Searches with a searcher that may already have a used hash table. `past`
/// holds the hashes of the earlier positions of the game.
fn search_with(
    searcher: &mut Searcher<PstEval>,
    pos: &Position,
    past: &[u64],
    depth: u32,
) -> SearchResult {
    let limits = Limits { depth: Some(depth), ..Limits::default() };
    searcher.search(pos, past, &limits, &NeverStop, &mut |_| {})
}

/// Searches one position to a fixed depth, starting with an empty memory.
fn search_fen(fen: &str, depth: u32, features: Features) -> SearchResult {
    search_with(&mut new_searcher(features), &read(fen), &[], depth)
}

fn best_uci(result: &SearchResult) -> String {
    result.best_move.expect("the position has legal moves").to_uci()
}

/// The feature combinations under test, each with a name for error messages.
fn feature_sets() -> Vec<(&'static str, Features)> {
    let base = Features::default();
    vec![
        ("defaults", base),
        ("null move", Features { null_move: true, ..base }),
        ("late-move reductions", Features { late_move_reductions: true, ..base }),
        ("reverse futility", Features { reverse_futility: true, ..base }),
        ("aspiration", Features { aspiration: true, ..base }),
        ("see", Features { see: true, ..base }),
        (
            "late-move reductions + reverse futility",
            Features { late_move_reductions: true, reverse_futility: true, ..base },
        ),
        (
            "late-move reductions + hopeless moves",
            Features { late_move_reductions: true, hopeless_moves: true, ..base },
        ),
        (
            "late-move reductions + better history",
            Features { late_move_reductions: true, better_history: true, ..base },
        ),
        ("the first five", the_first_five()),
        ("everything", Features::all()),
    ]
}

/// Everything on but the techniques of `docs/v0.3-search-steps.md`.
fn the_first_five() -> Features {
    Features { hopeless_moves: false, better_history: false, better_clock: false, ..Features::all() }
}

/// A technique is switched on by default only after it has passed a match.
#[test]
fn the_newest_techniques_are_off_unless_asked_for() {
    let defaults = Features::default();
    assert!(!defaults.hopeless_moves && !defaults.better_history && !defaults.better_clock);
    let all = Features::all();
    assert!(all.hopeless_moves && all.better_history && all.better_clock);
}

/// A position with one clearly best move.
struct Puzzle {
    name: &'static str,
    fen: &'static str,
    /// The solution, with the opponent's replies. The first move is the one
    /// the search has to find.
    line: &'static str,
    /// Search this deep.
    depth: u32,
    /// If the solution is a forced checkmate: in how many moves.
    mate_in: Option<i32>,
}

const PUZZLES: [Puzzle; 14] = [
    // ---- Mate in 1 ----
    Puzzle {
        // 1...Ra1#. White's own pawns shut the king in.
        name: "back-rank mate, Black to move",
        fen: "r5k1/5ppp/8/8/8/8/5PPP/6K1 b - - 0 1",
        line: "a8a1",
        depth: 3,
        mate_in: Some(1),
    },
    Puzzle {
        // 1.Nf7#. The black king is boxed in by its own rook and pawns.
        name: "smothered mate",
        fen: "6rk/6pp/7N/8/8/8/8/6K1 w - - 0 1",
        line: "h6f7",
        depth: 3,
        mate_in: Some(1),
    },
    Puzzle {
        // 1.Rxd8#. The queen is not defended, and taking it is also mate.
        name: "taking a queen on the back rank",
        fen: "3q2k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1",
        line: "d1d8",
        depth: 3,
        mate_in: Some(1),
    },
    Puzzle {
        // 1.Qg7#, guarded by the king. 1.Qg6 would be stalemate, and other
        // queen moves let the king out.
        name: "mate, not stalemate, with king and queen",
        fen: "7k/8/5K2/8/8/8/8/6Q1 w - - 0 1",
        line: "g1g7",
        depth: 3,
        mate_in: Some(1),
    },
    // ---- Mate in 2 ----
    Puzzle {
        // 1.Qd8+ Rxd8 (the only legal move) 2.Rxd8#.
        name: "queen sacrifice on the back rank",
        fen: "r5k1/5ppp/8/8/8/8/3Q1PPP/3R2K1 w - - 0 1",
        line: "d2d8 a8d8 d1d8",
        depth: 5,
        mate_in: Some(2),
    },
    Puzzle {
        // 1.Qxf8+ Kxf8 (the only legal move) 2.Rd8#; the knight on e7 takes
        // the king's last escape square and cannot help. The first move gives
        // a queen for a rook, so static exchange evaluation calls it a losing
        // capture. It may be tried late, but it must not be thrown away.
        name: "mate that starts with a losing capture",
        fen: "1Q3rk1/4nppp/8/8/8/8/5PPP/3R2K1 w - - 0 1",
        line: "b8f8 g8f8 d1d8",
        depth: 5,
        mate_in: Some(2),
    },
    Puzzle {
        // 1.c8=R! Ka6 (the only legal move) 2.Ra8#. 1.c8=Q is stalemate, and
        // a bishop or a knight is not enough to win with.
        // Depth 4 is enough to see the mate. The extra depth is there because
        // lines that make a queen score higher than a rook until the mate is
        // seen, and reverse futility pruning can then cut the rook move short.
        name: "promote to a rook to avoid stalemate",
        fen: "8/k1P5/2K5/8/8/8/8/8 w - - 0 1",
        line: "c7c8r a7a6 c8a8",
        depth: 8,
        mate_in: Some(2),
    },
    Puzzle {
        // 1.Rb7 Kg8 (the only legal move) 2.Rc8#. A quiet first move. The
        // other way round, 1.Rc7 Kg8, fails: the knight blocks Rb8.
        name: "two rooks, quiet first move",
        fen: "1N5k/8/8/8/8/8/8/1RR3K1 w - - 0 1",
        line: "b1b7 h8g8 c1c8",
        depth: 5,
        mate_in: Some(2),
    },
    // ---- Mate in 3 ----
    Puzzle {
        // 1.Nh6+ (check from knight and queen at once) Kh8 2.Qg8+ Rxg8
        // 3.Nf7#. Black's replies are all forced. After any other knight move
        // the king can simply take a queen that lands on g8.
        name: "smothered mate with a queen sacrifice",
        fen: "r4rk1/pp3Npp/8/8/2Q5/8/5PPP/6K1 w - - 0 1",
        line: "f7h6 g8h8 c4g8 f8g8 h6f7",
        depth: 6,
        mate_in: Some(3),
    },
    Puzzle {
        // The same position with colours swapped and the board flipped:
        // 1...Nh3+ 2.Kh1 Qg1+ 3.Rxg1 Nf2#.
        name: "smothered mate with a queen sacrifice, Black to move",
        fen: "6k1/5ppp/8/2q5/8/8/PP3nPP/R4RK1 b - - 0 1",
        line: "f2h3 g1h1 c5g1 f1g1 h3f2",
        depth: 6,
        mate_in: Some(3),
    },
    // ---- Winning material ----
    Puzzle {
        // 1.Nxd5 wins a bishop that nothing defends.
        name: "taking a hanging bishop",
        fen: "6k1/5ppp/8/3b4/8/2N5/5PPP/6K1 w - - 0 1",
        line: "c3d5",
        depth: 5,
        mate_in: None,
    },
    Puzzle {
        // 1.Ne7+ attacks king and queen. The king must move; 2.Nxc6.
        // Without the fork White stays a queen for a knight down, at best.
        name: "knight fork of king and queen",
        fen: "6k1/5ppp/2q5/3N4/8/8/5PPP/6K1 w - - 0 1",
        line: "d5e7 g8f8 e7c6",
        depth: 5,
        mate_in: None,
    },
    Puzzle {
        // 1.Re1+ and the king has to step aside, leaving the queen behind it
        // to be taken: 2.Rxe8.
        name: "rook check through the king to the queen",
        fen: "4q3/8/8/4k3/8/8/6PP/R5K1 w - - 0 1",
        line: "a1e1 e5d6 e1e8",
        depth: 5,
        mate_in: None,
    },
    Puzzle {
        // 1.a8=Q also guards h1 along the long diagonal, so 1...h1=Q 2.Qxh1.
        // After anything but a queen or bishop on a8, Black promotes and is
        // much better, and a bishop is not enough to win with.
        name: "promotion race",
        fen: "8/P7/8/8/8/6k1/1K5p/8 w - - 0 1",
        line: "a7a8q h2h1q a8h1",
        depth: 5,
        mate_in: None,
    },
];

/// Checks the puzzles themselves, using only the rules of chess and not the
/// search. If this fails, a puzzle was written down wrongly, and failures in
/// the tests below say nothing about the search.
#[test]
fn puzzle_solutions_are_legal_and_mates_really_are_mate() {
    for puzzle in &PUZZLES {
        let mut game = Game::new(read(puzzle.fen));
        for mv in puzzle.line.split_whitespace() {
            game.play_uci(mv).unwrap_or_else(|problem| panic!("{}: {problem}", puzzle.name));
        }
        let is_mate = matches!(game.status(), GameStatus::Checkmate { .. });
        assert_eq!(is_mate, puzzle.mate_in.is_some(), "{}", puzzle.name);
        if let Some(moves) = puzzle.mate_in {
            let plies = puzzle.line.split_whitespace().count() as i32;
            assert_eq!(plies, 2 * moves - 1, "{}", puzzle.name);
        }
    }
}

#[test]
fn every_feature_combination_finds_the_clearly_best_move() {
    for puzzle in &PUZZLES {
        let expected = puzzle.line.split_whitespace().next().unwrap();
        for (set_name, features) in feature_sets() {
            let result = search_fen(puzzle.fen, puzzle.depth, features);
            assert_eq!(
                best_uci(&result),
                expected,
                "{} with {set_name}, score {:?}",
                puzzle.name,
                result.score
            );
        }
    }
}

// ---- Null-move pruning and zugzwang ----
//
// Null-move pruning assumes that having to move is never a disadvantage. In
// king-and-pawn endings that is often false ("zugzwang"), so the search must
// not use it for a side that has nothing but king and pawns.

/// White to move plays 1.Kf5, guarding e4 and attacking e5. Black would love
/// to pass, but every king move gives up the e5 pawn: 1...Kc5 2.Kxe5. Any
/// other white move loses the e4 pawn to 1...Kxe4 instead.
const ZUGZWANG_WINS_A_PAWN: &str = "8/8/8/4p1K1/3kP3/8/8/8 w - - 0 1";

/// 1.e7! Kf7 (the only legal move) 2.Kd7 and the pawn promotes. If Black
/// could pass after 1.e7, there would be no win. King moves only draw: Black
/// gets in front of the pawn with 1...Ke7.
const ZUGZWANG_PROMOTES: &str = "4k3/8/3KP3/8/8/8/8/8 w - - 0 1";

#[test]
fn zugzwang_in_pawn_endings_is_still_understood() {
    for (set_name, features) in feature_sets() {
        let result = search_fen(ZUGZWANG_WINS_A_PAWN, 8, features);
        assert_eq!(best_uci(&result), "g5f5", "{set_name}");
        assert!(
            matches!(result.score, Score::Centipawns(cp) if cp > 50),
            "White wins a pawn, but the score with {set_name} was {:?}",
            result.score
        );

        let result = search_fen(ZUGZWANG_PROMOTES, 6, features);
        assert_eq!(best_uci(&result), "e6e7", "{set_name}");
        match result.score {
            Score::Centipawns(cp) => assert!(cp > 500, "score with {set_name} was {cp}"),
            Score::Mate(n) => assert!(n > 0, "mate score with {set_name} was {n}"),
        }
    }
}

/// The direct check. With only kings and pawns on the board, null-move
/// pruning must never act, so switching it on may not change anything at
/// all, down to the exact number of positions visited. (No pawn here can
/// promote early enough for a new queen to bring null-move pruning in.)
#[test]
fn null_move_changes_nothing_with_only_kings_and_pawns() {
    let null_move_only = Features { null_move: true, ..Features::default() };
    for fen in [ZUGZWANG_WINS_A_PAWN, "8/pp3k2/8/8/8/8/PP3K2/8 w - - 0 1"] {
        let without = search_fen(fen, 7, Features::default());
        let with = search_fen(fen, 7, null_move_only);
        assert_eq!(with.nodes, without.nodes, "{fen}");
        assert_eq!(with.score, without.score, "{fen}");
        assert_eq!(with.best_move, without.best_move, "{fen}");
    }
}

/// The same for skipping hopeless moves: in these endings the quiet moves
/// decide the game. Late-move reductions are on, because without them there
/// are hardly any searches in which a move could be skipped.
#[test]
fn no_move_is_skipped_with_only_kings_and_pawns() {
    let reductions = Features { late_move_reductions: true, ..Features::default() };
    let skipping = Features { hopeless_moves: true, ..reductions };
    for fen in [ZUGZWANG_WINS_A_PAWN, "8/pp3k2/8/8/8/8/PP3K2/8 w - - 0 1"] {
        assert_eq!(search_fen(fen, 7, skipping).nodes, search_fen(fen, 7, reductions).nodes, "{fen}");
    }
    // With a knight added for each side it does make a difference.
    let fen = "8/pp3kn1/8/8/8/8/PP3KN1/8 w - - 0 1";
    assert!(search_fen(fen, 7, skipping).nodes < search_fen(fen, 7, reductions).nodes);
}

/// Here both sides have a piece, so null-move pruning is in use, and the
/// depth gives it plenty of chances to go wrong.
#[test]
fn null_move_still_finds_the_right_move_with_a_minor_piece() {
    // 1.Ne7+ attacks king and rook: 1...Kf8 2.Nxc8 and White is a knight up.
    // Otherwise Black has a rook for a knight, and threatens 1...Rc1#.
    let fen = "2r3k1/5ppp/8/3N4/8/8/5PPP/6K1 w - - 0 1";
    for (set_name, features) in feature_sets() {
        let result = search_fen(fen, 7, features);
        assert_eq!(best_uci(&result), "d5e7", "{set_name}");
        match result.score {
            Score::Centipawns(cp) => assert!(cp > 200, "score with {set_name} was {cp}"),
            Score::Mate(n) => panic!("there is no forced mate here, but {set_name} says {n}"),
        }
    }
}

// ---- Checkmate scores ----

/// How many moves too long a reported mate may be with everything on. The
/// new techniques skip some lines, so a slightly longer mate would be
/// acceptable. A mate reported as shorter than it can be is always a bug.
const MATE_TOLERANCE: i32 = 1;

#[test]
fn mates_found_with_everything_on_have_the_right_length() {
    for puzzle in &PUZZLES {
        let Some(shortest) = puzzle.mate_in else { continue };
        let result = search_fen(puzzle.fen, puzzle.depth, Features::all());
        match result.score {
            Score::Mate(n) => assert!(
                (shortest..=shortest + MATE_TOLERANCE).contains(&n),
                "{}: reported mate in {n}, the shortest is {shortest}",
                puzzle.name
            ),
            other => panic!("{}: expected a mate score, got {other:?}", puzzle.name),
        }
    }
}

#[test]
fn being_mated_gives_a_negative_mate_score() {
    let cases = [
        // 1...Kg8 (forced) 2.Rc8#: mated in 1.
        ("1N5k/1R6/8/8/8/8/8/2R3K1 b - - 0 1", 4, 1),
        // 1...Kh8 (forced) 2.Qg8+ Rxg8 (forced) 3.Nf7#: mated in 2.
        ("r4rk1/pp4pp/7N/8/2Q5/8/5PPP/6K1 b - - 0 1", 6, 2),
    ];
    for (fen, depth, moves) in cases {
        let result = search_fen(fen, depth, Features::all());
        match result.score {
            Score::Mate(n) => assert!(
                (moves..=moves + MATE_TOLERANCE).contains(&-n),
                "{fen}: reported {n}, expected about -{moves}"
            ),
            other => panic!("{fen}: expected a negative mate score, got {other:?}"),
        }
    }
}

/// splitmix64, a published generator by Sebastiano Vigna.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % limit as u64) as usize
    }
}

/// Puts these pieces on random squares until that gives a possible position.
fn random_position(random: &mut Random, pieces: &str) -> Position {
    loop {
        let mut board = [None; 64];
        for piece in pieces.chars() {
            let sq = random.below(64);
            // Pawns cannot stand on the first or the last rank.
            let allowed = !piece.eq_ignore_ascii_case(&'p') || (8..56).contains(&sq);
            if board[sq].is_some() || !allowed {
                break;
            }
            board[sq] = Some(piece);
        }
        if board.iter().flatten().count() < pieces.len() {
            continue;
        }
        let rows: Vec<String> = board
            .chunks(8)
            .map(|row| row.iter().map(|sq| sq.map_or("1".to_string(), String::from)).collect())
            .collect();
        let side = ["w", "b"][random.below(2)];
        if let Ok(pos) = Position::from_fen(&format!("{} {side} - - 0 1", rows.join("/"))) {
            return pos;
        }
    }
}

/// Skipping moves must never lead to a checkmate that is not there. So look
/// at many random positions in which one side has a lot more, and whenever a
/// forced mate is announced, check it with the v0.1.0 search, which looks at
/// every move. The weaker side always has a piece, because with only king and
/// pawns nothing is skipped.
#[test]
fn every_checkmate_that_is_announced_is_real() {
    let mut random = Random(24);
    let hopeless = Features { late_move_reductions: true, hopeless_moves: true, ..Features::default() };
    let (mut giving, mut getting) = (0, 0);
    for pieces in ["KQRkn", "KRRkb", "KQQkrp", "KQNPkn", "kqrKNP"] {
        for _ in 0..150 {
            let pos = random_position(&mut random, pieces);
            for features in [hopeless, Features::all()] {
                let result = search_with(&mut new_searcher(features), &pos, &[], 5);
                let Score::Mate(announced) = result.score else { continue };
                // A mate in N needs depth 2N, being mated in N one ply more.
                let depth = 2 * announced.unsigned_abs() + u32::from(announced < 0);
                let exact = search_with(&mut new_searcher(Features::default()), &pos, &[], depth);
                let Score::Mate(shortest) = exact.score else {
                    panic!("{}: mate {announced} announced, but it is {:?}", pos.to_fen(), exact.score)
                };
                assert_eq!(shortest.signum(), announced.signum(), "{}", pos.to_fen());
                assert!(shortest.abs() <= announced.abs(), "{}: {announced}, not {shortest}", pos.to_fen());
                giving += u32::from(announced > 0);
                getting += u32::from(announced < 0);
            }
        }
    }
    assert!(giving > 100 && getting > 20, "only {giving} and {getting} mates were checked");
}

// ---- Same answer every time, and less work ----

/// An ordinary middlegame position with all the minor pieces still on.
const MIDDLEGAME: &str = "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10";

#[test]
fn the_same_search_gives_the_same_answer_with_everything_on() {
    let kiwipete = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";
    for fen in [MIDDLEGAME, kiwipete] {
        let first = search_fen(fen, 5, Features::all());
        let second = search_fen(fen, 5, Features::all());
        assert_eq!(first.best_move, second.best_move, "{fen}");
        assert_eq!(first.score, second.score, "{fen}");
        assert_eq!(first.nodes, second.nodes, "{fen}");
    }
}

#[test]
fn everything_on_visits_fewer_positions_than_the_defaults() {
    let defaults = search_fen(MIDDLEGAME, 5, Features::default()).nodes;
    let everything = search_fen(MIDDLEGAME, 5, Features::all()).nodes;
    assert!(everything < defaults, "everything on: {everything} positions, defaults: {defaults}");
}

/// A switch that is not connected to anything would pass every other test
/// here. If it does something, the number of positions visited changes.
#[test]
fn every_switch_does_something() {
    let base = Features::default();
    let nodes = |features: Features| search_fen(MIDDLEGAME, 5, features).nodes;

    let defaults = nodes(base);
    assert_ne!(nodes(Features { null_move: true, ..base }), defaults, "null move");
    assert_ne!(nodes(Features { aspiration: true, ..base }), defaults, "aspiration");
    assert_ne!(nodes(Features { see: true, ..base }), defaults, "see");

    let with_reductions = Features { late_move_reductions: true, ..base };
    let reductions = nodes(with_reductions);
    assert_ne!(reductions, defaults, "late-move reductions");
    // Reverse futility pruning needs late-move reductions to have an effect.
    assert_ne!(
        nodes(Features { reverse_futility: true, ..with_reductions }),
        reductions,
        "reverse futility"
    );
    // So does skipping hopeless moves.
    assert_ne!(nodes(Features { hopeless_moves: true, ..with_reductions }), reductions, "hopeless moves");
    assert_ne!(nodes(Features { better_history: true, ..base }), defaults, "better history");
}

// ---- Draw rules ----

/// The winning side has a rook and a pawn against a bare king, but the
/// 50-move counter stands at 98. After any move that is not a pawn move, the
/// other king moves and the game is drawn. Only a pawn move keeps the win.
#[test]
fn a_pawn_move_is_found_just_before_the_fifty_move_draw() {
    let cases = [
        // The same position for both colours: first with the counter at 0,
        // then with the counter at 98.
        ("8/8/8/3k4/8/8/4P3/R3K3 w - - 0 1", "8/8/8/3k4/8/8/4P3/R3K3 w - - 98 90"),
        ("r3k3/4p3/8/8/3K4/8/8/8 b - - 0 1", "r3k3/4p3/8/8/3K4/8/8/8 b - - 98 90"),
    ];
    for (fresh, nearly_drawn) in cases {
        let nearly_drawn = read(nearly_drawn);
        for (set_name, features) in feature_sets() {
            for memory_filled_first in [false, true] {
                let mut searcher = new_searcher(features);
                if memory_filled_first {
                    // Fill the hash table with scores from when the draw was
                    // still far away. They must not hide the draw.
                    search_with(&mut searcher, &read(fresh), &[], 6);
                }
                let result = search_with(&mut searcher, &nearly_drawn, &[], 6);
                let best = result.best_move.unwrap();
                assert_eq!(
                    nearly_drawn.piece_type_on(best.from()),
                    Some(PieceType::Pawn),
                    "with {set_name} (memory filled first: {memory_filled_first}), \
                     played {best}, which allows a 50-move draw"
                );
            }
        }
    }
}

/// Plays `first`, some reply, and then both moves backwards, so that the
/// starting position is on the board again with the same side to move.
/// Playing `first` once more would then repeat a position.
fn play_there_and_back(start: &Position, first: &str) -> Game {
    let backwards = |mv: &str| format!("{}{}", &mv[2..4], &mv[0..2]);
    let mut after_first = Game::new(*start);
    after_first.play_uci(first).unwrap();

    for reply in legal_moves(after_first.position()).iter() {
        let reply = reply.to_uci();
        let mut game = after_first.clone();
        let all_legal = game.play_uci(&reply).is_ok()
            && game.play_uci(&backwards(first)).is_ok()
            && game.play_uci(&backwards(&reply)).is_ok();
        if all_legal && game.position().hash() == start.hash() {
            return game;
        }
    }
    panic!("no way to play {first} there and back in {}", start.to_fen());
}

/// White is a rook up. First ask Tal for its favourite move. Then set up a
/// game in which that move has already been played and taken back, so playing
/// it again would repeat the position, which the search counts as a draw.
/// Now it must choose something else and still see that it is winning.
#[test]
fn the_winning_side_avoids_a_repetition() {
    let start = read("6k1/8/8/8/8/8/8/R5K1 w - - 0 1");
    for (set_name, features) in feature_sets() {
        let favourite = best_uci(&search_with(&mut new_searcher(features), &start, &[], 6));
        let game = play_there_and_back(&start, &favourite);

        let result = search_with(&mut new_searcher(features), game.position(), game.past_hashes(), 6);
        assert_ne!(best_uci(&result), favourite, "{set_name} repeats the position");
        match result.score {
            Score::Centipawns(cp) => assert!(cp > 300, "score with {set_name} was {cp}"),
            Score::Mate(n) => assert!(n > 0, "mate score with {set_name} was {n}"),
        }
    }
}

/// The other side of the same coin: Black is a rook down, and 1...Kh8 would
/// repeat a position from earlier in the game. That is by far its best move.
#[test]
fn the_losing_side_takes_a_repetition() {
    let mut game = Game::new(read("6k1/8/8/8/8/8/8/R5K1 b - - 0 1"));
    for mv in ["g8h8", "a1a2", "h8g8", "a2a1"] {
        game.play_uci(mv).unwrap();
    }
    for (set_name, features) in feature_sets() {
        let result = search_with(&mut new_searcher(features), game.position(), game.past_hashes(), 6);
        assert_eq!(best_uci(&result), "g8h8", "{set_name}");
        assert_eq!(result.score, Score::Centipawns(0), "{set_name}");
    }
}
