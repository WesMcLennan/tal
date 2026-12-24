//! Building the block-list from the test openings.
//!
//! `blocklist.rs` explains why there is a list and owns its format. This
//! file fills it: it plays through every game of the opening file and notes
//! every position on the way, from each game's starting position to its
//! last.
//!
//! The mirror image of each position goes on the list as well. The network
//! cannot tell the two apart (`mirror.rs` explains why), so training on one
//! would be training on the other.
//!
//! Then it checks the list against reality. The matches already played are
//! saved under `results/`, and the opening of every one of those games came
//! from the same file. So every opening found there must be on the list. If
//! one is not, the list was built from the wrong file or our reader has a
//! bug, and no list is written.
//!
//! How a saved game records its opening depends on the opening file. The
//! design document speaks of `FEN` tags (the starting position as text). The
//! games saved so far have none: their openings are written out as moves,
//! each marked `{book}` by the referee program. Both are understood here. A
//! game with neither is an error, because then the check would pass without
//! having checked anything.

use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use tal_core::position::Position;

use crate::blocklist::{record_key, BlockList};
use crate::manifest::{bare_name, beside, prepare_output, Manifest, Program, VALID};
use crate::mirror::mirror;
use crate::pgn::PgnReader;
use crate::pretty::with_commas;
use crate::record::{Record, RESULT_UNKNOWN};
use crate::sha256::sha256;

/// What the opening file contained.
#[derive(Debug)]
pub struct Openings {
    pub games: u64,
    /// Positions reached, counting every visit.
    pub positions: u64,
    /// How many different ones are among them.
    pub different: u64,
    /// The keys of these, and of their mirror images.
    pub list: BlockList,
}

/// Plays through every game and collects the keys of every position and of its
/// mirror image.
pub fn collect(input: impl BufRead) -> Result<Openings, String> {
    let mut reader = PgnReader::new(input);
    let mut keys = Vec::new();
    let mut mirrored = Vec::new();
    let mut games = 0;
    while let Some(game) = reader.next_game()? {
        for pos in &game.replay()?.positions {
            let record = Record::from_position(pos, 0, RESULT_UNKNOWN, 0, 0).map_err(|e| game.blame(&e))?;
            keys.push(record_key(&record));
            mirrored.push(record_key(&mirror(&record)));
        }
        games += 1;
    }
    if games == 0 {
        return Err("there are no games in it".to_string());
    }
    let positions = keys.len() as u64;
    let reached = BlockList::from_keys(keys);
    let list = BlockList::from_keys([reached.keys(), &mirrored].concat());
    Ok(Openings { games, positions, different: reached.len() as u64, list })
}

/// Reads a block-list from disk, and refuses one that does not protect the
/// test positions.
///
/// An empty list would make every position look harmless.
///
/// And the first version of the `blocklist` command left the mirror images
/// out. Its lists look just like good ones, and would let positions into the
/// training data that the network cannot tell from test positions. One
/// position gives them away. Games normally begin with the usual starting
/// position, so it is on every list, and then its mirror image (the same
/// board with Black to move) has to be there too.
pub fn load_list(path: &Path) -> Result<BlockList, String> {
    let list = BlockList::load(path)?;
    if list.is_empty() {
        return Err(format!(
            "{} is an empty block-list. It would let the test openings into the training data",
            path.display()
        ));
    }
    let start = Record::from_position(&Position::startpos(), 0, RESULT_UNKNOWN, 0, 0)?;
    if list.contains_record(&start) && !list.contains_record(&mirror(&start)) {
        return Err(format!(
            "{} lacks the mirror images of the test positions, so it was made by an old version of \
             'tal-data blocklist'. Make it again with the present one",
            path.display()
        ));
    }
    Ok(list)
}

/// What the check of the saved games looked at.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SavedGames {
    pub files: u64,
    pub games: u64,
    /// Games whose opening was given by a `FEN` tag.
    pub with_fen: u64,
    /// Games whose opening was given by moves marked `{book}`.
    pub with_book_moves: u64,
}

/// Makes sure the opening of every game in `<results>/*/games.pgn` is on the
/// list.
pub fn check_saved_games(results: &Path, list: &BlockList) -> Result<SavedGames, String> {
    let mut seen = SavedGames::default();
    for path in saved_game_files(results)? {
        let place = |problem: String| format!("{}: {problem}", path.display());
        let file = File::open(&path).map_err(|e| place(e.to_string()))?;
        let mut reader = PgnReader::new(BufReader::new(file));
        while let Some(game) = reader.next_game().map_err(&place)? {
            let played = game.replay().map_err(&place)?;
            let has_fen = game.tag("FEN").map_err(&place)?.is_some();
            let book_moves: Vec<usize> =
                game.comments.iter().filter(|c| c.text == "book").map(|c| c.after_moves).collect();
            if !has_fen && book_moves.is_empty() {
                return Err(place(game.blame(
                    "it does not say which opening it started from (no FEN tag, no moves marked {book}), \
                     so the block-list cannot be checked against it",
                )));
            }

            // The starting position, and every position a book move led to.
            for at in std::iter::once(0).chain(book_moves.iter().copied()) {
                let pos = &played.positions[at];
                if !list.contains_position(pos).map_err(&place)? {
                    return Err(place(game.blame(&format!(
                        "this opening position is NOT on the block-list: {}",
                        pos.to_fen()
                    ))));
                }
            }
            seen.games += 1;
            seen.with_fen += u64::from(has_fen);
            seen.with_book_moves += u64::from(!book_moves.is_empty());
        }
        seen.files += 1;
    }
    if seen.games == 0 {
        return Err(format!("found no saved games in {}/*/games.pgn to check the list against", results.display()));
    }
    Ok(seen)
}

/// Every `games.pgn` one folder below `results`, in alphabetical order.
fn saved_game_files(results: &Path) -> Result<Vec<PathBuf>, String> {
    let trouble = |e: std::io::Error| format!("cannot look through {}: {e}", results.display());
    let mut files = Vec::new();
    for entry in fs::read_dir(results).map_err(trouble)? {
        let path = entry.map_err(trouble)?.path().join("games.pgn");
        if path.exists() {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// The `blocklist` command. Answers with the text to show.
pub fn run(opening_file: &Path, results: &Path, out: &Path) -> Result<String, String> {
    let program = Program::running()?;
    prepare_output(out)?;
    let bytes =
        fs::read(opening_file).map_err(|e| format!("cannot read the opening file {}: {e}", opening_file.display()))?;
    let openings = collect(&bytes[..]).map_err(|e| format!("{}: {e}", opening_file.display()))?;
    let saved = check_saved_games(results, &openings.list)?;

    openings.list.save(out)?;
    if load_list(out)? != openings.list {
        return Err(format!("{} does not read back as it was written", out.display()));
    }

    let mut manifest = Manifest::new("blocklist", VALID, &program);
    manifest.add("opening file", bare_name(opening_file));
    manifest.add("opening file bytes", bytes.len());
    manifest.add("opening file sha256", sha256(&bytes));
    manifest.add("games", openings.games);
    manifest.add("positions reached", openings.positions);
    manifest.add("different positions", openings.different);
    manifest.add("different keys, mirror images included", openings.list.len());
    manifest.add("saved games checked against the list", saved.games);
    manifest.add("of these with a FEN tag", saved.with_fen);
    manifest.add("of these with moves marked {book}", saved.with_book_moves);
    manifest.add("block-list sha256", sha256(&openings.list.to_bytes()));
    manifest.save(&beside(out))?;

    Ok(format!(
        "Block-list written to {}\n\
         \x20 games in the opening file   {:>10}\n\
         \x20 positions reached           {:>10}\n\
         \x20 different positions         {:>10}\n\
         \x20 different keys on the list  {:>10}   (every position and its mirror image)\n\
         \x20 saved games checked         {:>10}   ({} files; openings given by a FEN tag: {}, by book moves: {})\n\
         Every opening position in the saved games is on the list.\n",
        out.display(),
        with_commas(openings.games),
        with_commas(openings.positions),
        with_commas(openings.different),
        with_commas(openings.list.len() as u64),
        with_commas(saved.games),
        saved.files,
        with_commas(saved.with_fen),
        with_commas(saved.with_book_moves),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO_GAMES: &str = "[Event \"?\"]\n\n1. e4 e5 2. Nf3 1/2-1/2\n\n[Event \"?\"]\n\n1. e4 c5 1/2-1/2\n";

    #[test]
    fn every_position_of_every_game_is_collected() {
        let openings = collect(TWO_GAMES.as_bytes()).unwrap();
        // First game: the start and 3 more. Second: the start and 2 more.
        // The start and the board after 1. e4 occur in both.
        assert_eq!((openings.games, openings.positions, openings.different), (2, 7, 5));
        for fen in [
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1",
            "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2",
            "rnbqkbnr/pppp1ppp/8/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 1 2",
            "rnbqkbnr/pp1ppppp/8/2p5/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2",
            // The mirror images of these five.
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR b KQkq - 0 1",
            "rnbqkbnr/pppp1ppp/8/4p3/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 2",
            "rnbqkb1r/pppp1ppp/5n2/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 1 2",
            "rnbqkbnr/pppp1ppp/8/4p3/2P5/8/PP1PPPPP/RNBQKBNR b KQkq - 0 2",
        ] {
            assert!(openings.list.contains_position(&Position::from_fen(fen).unwrap()).unwrap(), "{fen}");
        }
        assert_eq!(openings.list.len(), 10);
        // The same board with the other side to move was never reached.
        let other = Position::from_fen("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 1").unwrap();
        assert!(!openings.list.contains_position(&other).unwrap());
    }

    #[test]
    fn a_position_whose_mirror_image_is_played_too_counts_once() {
        // Both games reach the board with pawns on e4 and e5. In the first it
        // is White's turn, in the second Black's: mirror images of each other.
        let openings = collect(&b"1. e4 e5 * 1. e3 e5 2. e4 *"[..]).unwrap();
        assert_eq!((openings.positions, openings.different), (7, 6));
        assert_eq!(openings.list.len(), 6 + 6 - 2);
    }

    #[test]
    fn a_bad_opening_file_gives_no_list() {
        assert!(collect(&b""[..]).unwrap_err().contains("no games"));
        assert!(collect(&b"1. e4 e4 *"[..]).unwrap_err().contains("fits no legal move"));
        // One good game does not excuse a bad one.
        assert!(collect(&b"1. e4 e5 * 1. e5 *"[..]).unwrap_err().contains("game 2"));
    }
}
