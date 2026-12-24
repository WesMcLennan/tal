//! Single chess moves in the notation people use.
//!
//! Books and chess sites write a move as `Nf3` (a knight goes to f3), `exd5`
//! (the pawn on the e-file captures on d5), `O-O` (castling king-side) or
//! `e8=Q+` (a pawn reaches e8, becomes a queen and gives check). This is
//! Standard Algebraic Notation, "SAN" for short.
//!
//! SAN is short because it leaves things out. `Nf3` does not say where the
//! knight came from, so it means nothing without the board it was played on.
//! To read it, we list the legal moves of that board and look for the one
//! that fits. **Exactly one** must fit. None means the text or the board is
//! wrong. Two or more mean the text is ambiguous. Both are errors: a guess
//! here would quietly put a wrong game on the board.
//!
//! When two knights can go to the same square, SAN adds a hint about where
//! the right one stands: its file (`Nbd2`), its rank (`N1d2`) or both
//! (`Nb1d2`). Only LEGAL moves count for this. If one of the two knights is
//! pinned (moving it would expose its own king to check), it cannot move, so
//! plain `Nd2` is enough, and must be understood.

use tal_core::movegen::{generate_pseudo_legal, has_legal_move};
use tal_core::position::Position;
use tal_core::types::*;

/// What the text of a move says, before it is compared with a board.
struct Wanted {
    piece: PieceType,
    /// The hint about where the piece comes from. Usually nothing.
    from_file: Option<u8>,
    from_rank: Option<u8>,
    to: Square,
    capture: bool,
    promotion: Option<PieceType>,
}

/// Finds the one legal move in `pos` that `text` describes.
///
/// Marks at the end (`+` check, `#` mate, `!` and `?` comments on how good
/// the move was) are accepted and ignored. Many programs leave check marks
/// out, so a missing or wrong one is not treated as an error.
///
/// An `x` (captures) must be there exactly when the move captures. If text
/// and board disagree about that, they are probably not in step any more.
pub fn parse_san(pos: &Position, text: &str) -> Result<Move, String> {
    let bare = text.trim_end_matches(['+', '#', '!', '?']);

    // Castling has its own spelling: capital letter O, or the digit zero.
    let castling = match bare {
        "O-O" | "0-0" => Some(FLAG_KING_CASTLE),
        "O-O-O" | "0-0-0" => Some(FLAG_QUEEN_CASTLE),
        _ => None,
    };
    let wanted = match castling {
        Some(_) => None,
        None => Some(read_shape(bare).ok_or_else(|| format!("'{text}' is not a chess move"))?),
    };

    let mut found: Vec<Move> = Vec::new();
    let mut list = MoveList::new();
    generate_pseudo_legal(pos, &mut list, false);
    for mv in list.iter() {
        let fits = match (&wanted, castling) {
            (Some(wanted), _) => fits(pos, mv, wanted),
            (None, Some(flag)) => mv.flag() == flag,
            (None, None) => false,
        };
        // `play` answers None if the move would leave the king in check.
        // This is where pinned pieces drop out.
        if fits && pos.play(mv).is_some() {
            found.push(mv);
        }
    }

    match found.as_slice() {
        [] => Err(format!("'{text}' fits no legal move")),
        [mv] => {
            if let Some(wanted) = &wanted {
                if wanted.capture && !mv.is_capture() {
                    return Err(format!("'{text}' says it captures, but there is nothing to capture"));
                }
                if !wanted.capture && mv.is_capture() {
                    return Err(format!("'{text}' would capture a piece, but is written without an 'x'"));
                }
            }
            Ok(*mv)
        }
        several => {
            let names: Vec<String> = several.iter().map(|mv| mv.to_uci()).collect();
            Err(format!("'{text}' is ambiguous: it could be {}", names.join(" or ")))
        }
    }
}

/// Does this move do what the text asks for? (Whether it is legal is checked
/// separately.)
fn fits(pos: &Position, mv: Move, wanted: &Wanted) -> bool {
    // Castling is only ever written O-O or O-O-O, never as a king move.
    let castles = mv.flag() == FLAG_KING_CASTLE || mv.flag() == FLAG_QUEEN_CASTLE;
    !castles
        && mv.to() == wanted.to
        && pos.piece_type_on(mv.from()) == Some(wanted.piece)
        && mv.promotion_piece() == wanted.promotion
        && wanted.from_file.is_none_or(|file| file == file_of(mv.from()))
        && wanted.from_rank.is_none_or(|rank| rank == rank_of(mv.from()))
}

/// Takes the text of a move apart, from the outside in:
///
/// ```text
///   [piece letter] [file] [rank] [x] square [=piece]
/// ```
///
/// Answers `None` if it does not have that shape.
fn read_shape(bare: &str) -> Option<Wanted> {
    let mut rest = bare.as_bytes();

    // A capital letter in front names the piece. Pawns have no letter.
    let piece = match rest.first()? {
        b'N' => PieceType::Knight,
        b'B' => PieceType::Bishop,
        b'R' => PieceType::Rook,
        b'Q' => PieceType::Queen,
        b'K' => PieceType::King,
        _ => PieceType::Pawn,
    };
    if piece != PieceType::Pawn {
        rest = &rest[1..];
    }

    // A capital letter at the end is what a pawn turns into. The standard
    // spelling is `e8=Q`; some programs write `e8Q`.
    let promotion = match rest.last()? {
        b'N' => Some(PieceType::Knight),
        b'B' => Some(PieceType::Bishop),
        b'R' => Some(PieceType::Rook),
        b'Q' => Some(PieceType::Queen),
        _ => None,
    };
    if promotion.is_some() {
        if piece != PieceType::Pawn {
            return None;
        }
        rest = &rest[..rest.len() - 1];
        rest = rest.strip_suffix(b"=").unwrap_or(rest);
    }

    // The two characters before that are the square the piece goes to.
    let (before, square) = rest.split_at(rest.len().checked_sub(2)?);
    let to = parse_square(std::str::from_utf8(square).ok()?)?;

    let (hint, capture) = match before.strip_suffix(b"x") {
        Some(hint) => (hint, true),
        None => (before, false),
    };
    let (from_file, from_rank) = match hint {
        [] => (None, None),
        [file @ b'a'..=b'h'] => (Some(file - b'a'), None),
        [rank @ b'1'..=b'8'] => (None, Some(rank - b'1')),
        [file @ b'a'..=b'h', rank @ b'1'..=b'8'] => (Some(file - b'a'), Some(rank - b'1')),
        _ => return None,
    };
    // A capturing pawn is always named by its file: `exd5`, never `xd5`.
    if piece == PieceType::Pawn && capture && from_file.is_none() {
        return None;
    }

    Some(Wanted { piece, from_file, from_rank, to, capture, promotion })
}

/// Writes a legal move in standard notation. The opposite of `parse_san`.
///
/// The tests use this to check the reader: every legal move, written and
/// read back, must be the same move again.
pub fn move_to_san(pos: &Position, mv: Move) -> Result<String, String> {
    let after = pos.play(mv).ok_or_else(|| format!("{mv} is not legal here"))?;
    let piece = pos.piece_type_on(mv.from()).ok_or_else(|| format!("{mv} starts on an empty square"))?;

    let mut text = String::new();
    if mv.flag() == FLAG_KING_CASTLE {
        text.push_str("O-O");
    } else if mv.flag() == FLAG_QUEEN_CASTLE {
        text.push_str("O-O-O");
    } else {
        if piece == PieceType::Pawn {
            if mv.is_capture() {
                text.push((b'a' + file_of(mv.from())) as char);
            }
        } else {
            text.push(piece.to_char().to_ascii_uppercase());
            text.push_str(&origin_hint(pos, mv, piece));
        }
        if mv.is_capture() {
            text.push('x');
        }
        text.push_str(&square_name(mv.to()));
        if let Some(promoted) = mv.promotion_piece() {
            text.push('=');
            text.push(promoted.to_char().to_ascii_uppercase());
        }
    }

    if after.in_check() {
        text.push(if has_legal_move(&after) { '+' } else { '#' });
    }
    Ok(text)
}

/// The hint about where a piece comes from: nothing if only one piece of its
/// kind can legally go there; else its file if that tells them apart, else
/// its rank, else both.
fn origin_hint(pos: &Position, mv: Move, piece: PieceType) -> String {
    let mut rivals = 0;
    let mut same_file = false;
    let mut same_rank = false;
    let mut list = MoveList::new();
    generate_pseudo_legal(pos, &mut list, false);
    for other in list.iter() {
        if other.from() != mv.from()
            && other.to() == mv.to()
            && pos.piece_type_on(other.from()) == Some(piece)
            && pos.play(other).is_some()
        {
            rivals += 1;
            same_file |= file_of(other.from()) == file_of(mv.from());
            same_rank |= rank_of(other.from()) == rank_of(mv.from());
        }
    }
    let name = square_name(mv.from());
    if rivals == 0 {
        String::new()
    } else if !same_file {
        name[..1].to_string()
    } else if !same_rank {
        name[1..].to_string()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tal_core::movegen::legal_moves;

    fn pos(fen: &str) -> Position {
        Position::from_fen(fen).unwrap()
    }

    /// What `text` means on this board, as "e2e4"-style coordinates.
    fn read(fen: &str, text: &str) -> Result<String, String> {
        parse_san(&pos(fen), text).map(|mv| mv.to_uci())
    }

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    #[test]
    fn plain_moves() {
        assert_eq!(read(START, "e4").unwrap(), "e2e4");
        assert_eq!(read(START, "Nf3").unwrap(), "g1f3");
        // More detail than needed does no harm.
        assert_eq!(read(START, "Ng1f3").unwrap(), "g1f3");
    }

    #[test]
    fn marks_at_the_end_are_ignored() {
        for text in ["Nf3!", "Nf3?!", "Nf3+", "Nf3#", "Nf3+!!", "Nf3??"] {
            assert_eq!(read(START, text).unwrap(), "g1f3", "{text}");
        }
    }

    #[test]
    fn captures() {
        let fen = "rnbqkbnr/ppp1pppp/8/3p4/4P3/2N5/PPPP1PPP/R1BQKBNR w KQkq - 0 3";
        assert_eq!(read(fen, "exd5").unwrap(), "e4d5");
        assert_eq!(read(fen, "Nxd5").unwrap(), "c3d5");
        // The "x" must agree with the board, both ways.
        assert!(read(fen, "Nd5").unwrap_err().contains("without an 'x'"));
        assert!(read(fen, "ed5").unwrap_err().contains("without an 'x'"));
        assert!(read(fen, "Nxe2").is_err());
        assert!(read(fen, "Nxb5").unwrap_err().contains("nothing to capture"));
        // A capturing pawn must be named by its file.
        assert!(read(fen, "xd5").is_err());
    }

    #[test]
    fn en_passant_is_written_like_any_pawn_capture() {
        let fen = "4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1";
        let mv = parse_san(&pos(fen), "exd6").unwrap();
        assert_eq!(mv.to_uci(), "e5d6");
        assert!(mv.is_en_passant());
        // Without the en passant right there is nothing on d6 to capture.
        assert!(read("4k3/8/8/3pP3/8/8/8/4K3 w - - 0 1", "exd6").is_err());
    }

    #[test]
    fn castling_in_both_spellings() {
        let white = "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1";
        let black = "r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 1";
        for (text, by_white, by_black) in [
            ("O-O", "e1g1", "e8g8"),
            ("0-0", "e1g1", "e8g8"),
            ("O-O-O", "e1c1", "e8c8"),
            ("0-0-0+", "e1c1", "e8c8"),
        ] {
            assert_eq!(read(white, text).unwrap(), by_white, "{text}");
            assert_eq!(read(black, text).unwrap(), by_black, "{text}");
        }
        // Castling written as a king move is not standard notation.
        assert!(read(white, "Kg1").is_err());
        // Without the right to castle it is illegal.
        assert!(read("r3k2r/8/8/8/8/8/8/R3K2R w kq - 0 1", "O-O").is_err());
        assert!(read(START, "O-O").is_err());
    }

    #[test]
    fn promotions() {
        let fen = "1n2k3/P7/8/8/8/8/8/4K3 w - - 0 1";
        assert_eq!(read(fen, "a8=Q").unwrap(), "a7a8q");
        assert_eq!(read(fen, "a8Q").unwrap(), "a7a8q");
        assert_eq!(read(fen, "a8=N").unwrap(), "a7a8n");
        assert_eq!(read(fen, "axb8=R+").unwrap(), "a7b8r");
        // Not saying what the pawn becomes is an error, and so is a king.
        assert!(read(fen, "a8").is_err());
        assert!(read(fen, "a8=K").is_err());
        assert!(read(fen, "a8=").is_err());
        // Only pawns can promote.
        assert!(read(fen, "Ke2=Q").is_err());
    }

    #[test]
    fn hints_tell_two_pieces_apart() {
        // Knights on b1 and f3 can both go to d2. Rooks on a1 and a5 can both
        // go to a3.
        let fen = "4k3/8/8/R7/8/5N2/8/RN2K3 w - - 0 1";
        assert!(read(fen, "Nd2").unwrap_err().contains("ambiguous"));
        assert_eq!(read(fen, "Nbd2").unwrap(), "b1d2");
        assert_eq!(read(fen, "Nfd2").unwrap(), "f3d2");
        assert_eq!(read(fen, "N1d2").unwrap(), "b1d2");
        assert!(read(fen, "Ra3").unwrap_err().contains("ambiguous"));
        assert_eq!(read(fen, "R1a3").unwrap(), "a1a3");
        assert_eq!(read(fen, "R5a3").unwrap(), "a5a3");
        assert!(read(fen, "Rcd2").is_err());
    }

    #[test]
    fn three_queens_can_need_file_and_rank() {
        // Queens on h4, e4 and h1 can all go to e1. The one on h4 shares its
        // file with one of the others and its rank with the other.
        let fen = "8/8/1k6/8/4Q2Q/8/K7/7Q w - - 0 1";
        for vague in ["Qe1", "Qhe1", "Q4e1"] {
            assert!(read(fen, vague).unwrap_err().contains("ambiguous"), "{vague}");
        }
        assert_eq!(read(fen, "Qh4e1").unwrap(), "h4e1");
        let board = pos(fen);
        let h4e1 = parse_san(&board, "Qh4e1").unwrap();
        assert_eq!(move_to_san(&board, h4e1).unwrap(), "Qh4e1");
    }

    #[test]
    fn a_pinned_piece_does_not_make_a_move_ambiguous() {
        // Both white knights reach e2, but the one on c3 is pinned to the
        // king on e1 by the bishop on b4. So "Ne2" can only be the knight
        // from g1, and needs no hint.
        let fen = "4k3/8/8/8/1b6/2N5/8/4K1N1 w - - 0 1";
        assert_eq!(read(fen, "Ne2").unwrap(), "g1e2");
        assert!(read(fen, "Nce2").is_err());
        let board = pos(fen);
        let e2 = parse_san(&board, "Ne2").unwrap();
        assert_eq!(move_to_san(&board, e2).unwrap(), "Ne2");

        // Take the bishop away and the same text is ambiguous.
        let free = "4k3/8/8/8/8/2N5/8/4K1N1 w - - 0 1";
        assert!(read(free, "Ne2").unwrap_err().contains("ambiguous"));
    }

    #[test]
    fn illegal_moves_are_errors() {
        // In check from the rook on e8: a move that ignores it is illegal.
        let fen = "4r1k1/8/8/8/8/8/P7/4K3 w - - 0 1";
        assert!(read(fen, "a3").is_err());
        assert!(read(fen, "Ke2").is_err());
        assert_eq!(read(fen, "Kd1").unwrap(), "e1d1");
        assert!(read(START, "e5").is_err());
        assert!(read(START, "Bc4").is_err());
    }

    #[test]
    fn text_that_is_not_a_move_is_an_error() {
        for text in [
            "", "+", "!", "x", "=Q", "N", "Nf", "Nf9", "Ni3", "e", "e44", "--", "Z0", "Nxxf3", "O-O-O-O", "O",
            "N\u{e9}3", "Ngg1f3", "e2-e4", "e8=QQ", "ex",
        ] {
            assert!(read(START, text).is_err(), "'{text}' was accepted");
        }
    }

    #[test]
    fn every_legal_move_reads_back_as_itself() {
        // Follows random games and checks every legal move on the way:
        // written in notation and read back, it must be the same move, and no
        // two legal moves of a position may be written the same way.
        let starts = [
            START,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            // Many queens and knights, so that hints of every kind occur.
            "1k6/8/2Q1Q3/8/2Q1Q3/8/N1N5/N1N3K1 w - - 0 1",
            "1k6/8/1n1n4/8/1n1n3r/8/r7/6K1 b - - 0 1",
        ];
        let mut rng = crate::rng::Rng::new(1);
        let mut checked = 0;
        for fen in starts {
            for _ in 0..20 {
                let mut board = pos(fen);
                for _ in 0..60 {
                    let moves = legal_moves(&board);
                    if moves.is_empty() {
                        break;
                    }
                    let mut texts = Vec::new();
                    for mv in moves.iter() {
                        let text = move_to_san(&board, mv).unwrap();
                        assert_eq!(parse_san(&board, &text), Ok(mv), "{text} in {}", board.to_fen());
                        texts.push(text);
                        checked += 1;
                    }
                    texts.sort();
                    assert!(texts.windows(2).all(|pair| pair[0] != pair[1]), "{texts:?}");
                    board = board.play(moves.get(rng.below(moves.len() as u64) as usize)).unwrap();
                }
            }
        }
        assert!(checked > 100_000, "only {checked} moves checked");
    }

    #[test]
    fn check_and_mate_marks_are_written() {
        let board = pos("6k1/5ppp/8/8/8/8/8/R3K2R w KQ - 0 1");
        let mate = parse_san(&board, "Ra8").unwrap();
        assert_eq!(move_to_san(&board, mate).unwrap(), "Ra8#");
        let board = pos("4k3/8/8/8/8/8/8/R3K3 w Q - 0 1");
        let check = parse_san(&board, "Ra8").unwrap();
        assert_eq!(move_to_san(&board, check).unwrap(), "Ra8+");
    }
}
