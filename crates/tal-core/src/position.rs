//! One chess position, and how a move changes it.
//!
//! A `Position` is everything needed to continue a game from here: where the
//! pieces are, whose turn it is, which castling moves are still allowed, the
//! en passant square, and the two move counters. It does not remember earlier
//! positions; that is the job of `game::Game`.
//!
//! A position is small (about 150 bytes) and cheap to copy. To try a move we
//! copy the position and change the copy, rather than changing it and then
//! undoing the change. That is a little slower but much harder to get wrong.

use crate::bitboard::*;
use crate::types::*;
use crate::zobrist::ZOBRIST;

// Castling rights, one bit each.
pub const CASTLE_WK: u8 = 1; // White may castle king-side
pub const CASTLE_WQ: u8 = 2; // White may castle queen-side
pub const CASTLE_BK: u8 = 4; // Black may castle king-side
pub const CASTLE_BQ: u8 = 8; // Black may castle queen-side

/// The normal starting position, written in FEN (see `Position::from_fen`).
pub const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// When a move touches one of these squares, some castling rights are lost:
/// moving the king or a rook, or capturing a rook on its home square.
const fn castle_mask_table() -> [u8; 64] {
    let mut table = [0b1111u8; 64];
    table[A1 as usize] = 0b1111 & !CASTLE_WQ;
    table[E1 as usize] = 0b1111 & !(CASTLE_WK | CASTLE_WQ);
    table[H1 as usize] = 0b1111 & !CASTLE_WK;
    table[A8 as usize] = 0b1111 & !CASTLE_BQ;
    table[E8 as usize] = 0b1111 & !(CASTLE_BK | CASTLE_BQ);
    table[H8 as usize] = 0b1111 & !CASTLE_BK;
    table
}
static CASTLE_MASK: [u8; 64] = castle_mask_table();

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Position {
    /// One bitboard per piece kind (both colours together).
    by_type: [Bitboard; 6],
    /// One bitboard per colour (all piece kinds together).
    by_color: [Bitboard; 2],
    /// What stands on each square, for quick "what is on e4?" lookups.
    board: [u8; 64],
    side: Color,
    castling: u8,
    /// Square a pawn could capture onto en passant, or `NO_SQUARE`.
    ep: Square,
    /// Half-moves since the last capture or pawn move (for the 50-move rule).
    halfmove: u16,
    /// Move number, starting at 1 and going up after each Black move.
    fullmove: u16,
    /// Zobrist hash of this position (see `zobrist`).
    hash: u64,
}

impl Position {
    pub(crate) fn empty() -> Position {
        Position {
            by_type: [0; 6],
            by_color: [0; 2],
            board: [NO_PIECE; 64],
            side: Color::White,
            castling: 0,
            ep: NO_SQUARE,
            halfmove: 0,
            fullmove: 1,
            hash: 0,
        }
    }

    /// The normal starting position.
    pub fn startpos() -> Position {
        Position::from_fen(START_FEN).expect("the start position is valid")
    }

    #[inline]
    pub fn side_to_move(&self) -> Color {
        self.side
    }

    /// Bitboard of one side's pieces of one kind.
    #[inline]
    pub fn pieces(&self, color: Color, pt: PieceType) -> Bitboard {
        self.by_type[pt.idx()] & self.by_color[color.idx()]
    }

    /// Bitboard of both sides' pieces of one kind.
    #[inline]
    pub fn pieces_of_type(&self, pt: PieceType) -> Bitboard {
        self.by_type[pt.idx()]
    }

    /// Bitboard of all of one side's pieces.
    #[inline]
    pub fn color_bb(&self, color: Color) -> Bitboard {
        self.by_color[color.idx()]
    }

    /// Bitboard of every occupied square.
    #[inline]
    pub fn occupancy(&self) -> Bitboard {
        self.by_color[0] | self.by_color[1]
    }

    #[inline]
    pub fn piece_on(&self, sq: Square) -> Option<(Color, PieceType)> {
        let code = self.board[sq as usize];
        if code == NO_PIECE {
            None
        } else {
            let color = if code >> 3 == 0 { Color::White } else { Color::Black };
            Some((color, PieceType::ALL[(code & 7) as usize]))
        }
    }

    #[inline]
    pub fn piece_type_on(&self, sq: Square) -> Option<PieceType> {
        let code = self.board[sq as usize];
        if code == NO_PIECE {
            None
        } else {
            Some(PieceType::ALL[(code & 7) as usize])
        }
    }

    #[inline]
    pub fn king_square(&self, color: Color) -> Square {
        self.pieces(color, PieceType::King).trailing_zeros() as Square
    }

    #[inline]
    pub fn castling_rights(&self) -> u8 {
        self.castling
    }

    #[inline]
    pub fn ep_square(&self) -> Square {
        self.ep
    }

    #[inline]
    pub fn halfmove_clock(&self) -> u16 {
        self.halfmove
    }

    #[inline]
    pub fn fullmove_number(&self) -> u16 {
        self.fullmove
    }

    #[inline]
    pub fn hash(&self) -> u64 {
        self.hash
    }

    #[inline]
    fn add_piece(&mut self, color: Color, pt: PieceType, sq: Square) {
        let b = bit(sq);
        self.by_type[pt.idx()] |= b;
        self.by_color[color.idx()] |= b;
        self.board[sq as usize] = piece_code(color, pt);
        self.hash ^= ZOBRIST.pieces[color.idx()][pt.idx()][sq as usize];
    }

    #[inline]
    fn remove_piece(&mut self, color: Color, pt: PieceType, sq: Square) {
        let b = bit(sq);
        self.by_type[pt.idx()] &= !b;
        self.by_color[color.idx()] &= !b;
        self.board[sq as usize] = NO_PIECE;
        self.hash ^= ZOBRIST.pieces[color.idx()][pt.idx()][sq as usize];
    }

    /// Every piece of either colour that attacks `sq`, given which squares are
    /// occupied.
    ///
    /// The trick: stand on `sq` and look outwards. If a knight's jump away from
    /// `sq` there is a knight, that knight attacks `sq`. Same for every other
    /// piece kind.
    ///
    /// `occupied` is asked for separately because the exchange counter in `see`
    /// takes pieces off the board as it goes.
    #[inline]
    pub fn attackers_to(&self, sq: Square, occupied: Bitboard) -> Bitboard {
        let s = sq as usize;
        let queens = self.pieces_of_type(PieceType::Queen);
        let diagonal = self.pieces_of_type(PieceType::Bishop) | queens;
        let straight = self.pieces_of_type(PieceType::Rook) | queens;
        // A white pawn attacks `sq` exactly when a black pawn standing on `sq`
        // would attack the white pawn's square, and the other way round.
        (PAWN_ATTACKS[Color::Black.idx()][s] & self.pieces(Color::White, PieceType::Pawn))
            | (PAWN_ATTACKS[Color::White.idx()][s] & self.pieces(Color::Black, PieceType::Pawn))
            | (KNIGHT_ATTACKS[s] & self.pieces_of_type(PieceType::Knight))
            | (KING_ATTACKS[s] & self.pieces_of_type(PieceType::King))
            | (bishop_attacks(sq, occupied) & diagonal)
            | (rook_attacks(sq, occupied) & straight)
    }

    /// Is `sq` attacked by any piece of colour `by`?
    ///
    /// This looks up all piece kinds every time, and does not stop at the first
    /// attacker it finds. That sounds wasteful but is faster. The answer is
    /// nearly always "no", so everything has to be looked up anyway, and every
    /// "can I stop here?" costs a little extra.
    pub fn is_square_attacked(&self, sq: Square, by: Color) -> bool {
        self.attackers_to(sq, self.occupancy()) & self.color_bb(by) != 0
    }

    /// Is the side to move in check?
    #[inline]
    pub fn in_check(&self) -> bool {
        self.is_square_attacked(self.king_square(self.side), self.side.flip())
    }

    /// Applies a move to this position, without checking that it is legal.
    /// The move must come from the move generator for this exact position.
    /// Most code should call `play` instead, which also checks legality.
    pub fn make_move(&mut self, mv: Move) {
        let from = mv.from();
        let to = mv.to();
        let flag = mv.flag();
        let us = self.side;
        let them = us.flip();
        let pt = self.piece_type_on(from).expect("a move must start on an occupied square");

        // Take the old en passant square and castling rights out of the hash.
        // The new ones go back in further down.
        if self.ep != NO_SQUARE {
            self.hash ^= ZOBRIST.ep_file[file_of(self.ep) as usize];
            self.ep = NO_SQUARE;
        }
        self.hash ^= ZOBRIST.castling[self.castling as usize];

        self.halfmove = self.halfmove.saturating_add(1);
        let mut ep_candidate = NO_SQUARE;

        if mv.is_capture() {
            // En passant is the one capture where the captured pawn is not on
            // the square we move to: it sits one rank behind it.
            let captured_sq = if flag == FLAG_EN_PASSANT {
                if us == Color::White { to - 8 } else { to + 8 }
            } else {
                to
            };
            let captured = self.piece_type_on(captured_sq).expect("a capture needs a target");
            self.remove_piece(them, captured, captured_sq);
            self.halfmove = 0;
        }

        self.remove_piece(us, pt, from);
        self.add_piece(us, mv.promotion_piece().unwrap_or(pt), to);

        if pt == PieceType::Pawn {
            self.halfmove = 0;
            if flag == FLAG_DOUBLE_PUSH {
                // Possibly an en passant chance for the opponent. Whether it
                // is a real one is decided at the end, once the move is done.
                let ep_sq = (from + to) / 2;
                if PAWN_ATTACKS[us.idx()][ep_sq as usize] & self.pieces(them, PieceType::Pawn) != 0 {
                    ep_candidate = ep_sq;
                }
            }
        }

        // Castling moves the rook as well as the king.
        if flag == FLAG_KING_CASTLE {
            self.remove_piece(us, PieceType::Rook, to + 1);
            self.add_piece(us, PieceType::Rook, to - 1);
        } else if flag == FLAG_QUEEN_CASTLE {
            self.remove_piece(us, PieceType::Rook, to - 2);
            self.add_piece(us, PieceType::Rook, to + 1);
        }

        self.castling &= CASTLE_MASK[from as usize] & CASTLE_MASK[to as usize];
        self.hash ^= ZOBRIST.castling[self.castling as usize];

        self.side = them;
        self.hash ^= ZOBRIST.side;
        if us == Color::Black {
            self.fullmove = self.fullmove.saturating_add(1);
        }

        // Only remember the en passant square if the opponent really has a
        // legal en passant capture. Otherwise two positions that are the same
        // for every practical purpose would get different hashes, and a draw
        // by repetition could be counted one short.
        if ep_candidate != NO_SQUARE {
            self.ep = ep_candidate;
            if self.has_legal_en_passant() {
                self.hash ^= ZOBRIST.ep_file[file_of(ep_candidate) as usize];
            } else {
                self.ep = NO_SQUARE;
            }
        }
    }

    /// With `self.ep` set: can the side to move actually capture there
    /// without leaving its own king in check?
    fn has_legal_en_passant(&self) -> bool {
        let us = self.side;
        let them = us.flip();
        let mut capturers = PAWN_ATTACKS[them.idx()][self.ep as usize] & self.pieces(us, PieceType::Pawn);
        while capturers != 0 {
            let from = pop_lsb(&mut capturers);
            if self.play(Move::new(from, self.ep, FLAG_EN_PASSANT)).is_some() {
                return true;
            }
        }
        false
    }

    /// Plays a move and returns the new position, or `None` if the move is
    /// illegal because it would leave the mover's own king in check.
    ///
    /// The move generator produces "pseudo-legal" moves: moves that follow how
    /// the pieces move but might leave the king in check. This is the filter
    /// that turns them into fully legal moves.
    #[inline]
    pub fn play(&self, mv: Move) -> Option<Position> {
        if self.leaves_own_king_attacked(mv) {
            return None;
        }
        let mut next = *self;
        next.make_move(mv);
        Some(next)
    }

    /// Would this move leave the mover's own king attacked?
    ///
    /// The answer needs only three things about the board after the move:
    /// where the king is, which squares are occupied, and which enemy pieces
    /// are left. All three are easy to work out from the board as it is now.
    /// So this is asked before the move is made, and a move that turns out to
    /// be illegal is never made at all.
    ///
    /// Castling moves two pieces, and the rook is ignored here. That is fine:
    /// the move generator only offers castling onto a safe square.
    #[inline]
    fn leaves_own_king_attacked(&self, mv: Move) -> bool {
        let us = self.side;
        let to = bit(mv.to());
        let mut occupied = (self.occupancy() & !bit(mv.from())) | to;
        let mut enemies = self.color_bb(us.flip()) & !to;
        if mv.is_en_passant() {
            // The captured pawn stands one rank behind the square we move to.
            let captured = if us == Color::White { to >> 8 } else { to << 8 };
            occupied &= !captured;
            enemies &= !captured;
        }
        let king_now = self.king_square(us);
        let king = if mv.from() == king_now { mv.to() } else { king_now };
        self.attackers_to(king, occupied) & enemies != 0
    }

    /// "Passes": the same position, but with the other side to move.
    ///
    /// Passing is not legal in chess. The search uses it as a thought
    /// experiment (see "null-move pruning" in `search`): if a side could skip
    /// its turn and still be fine, its position must be very good. Must not
    /// be called when the side to move is in check.
    pub fn play_null(&self) -> Position {
        let mut next = *self;
        if next.ep != NO_SQUARE {
            next.hash ^= ZOBRIST.ep_file[file_of(next.ep) as usize];
            next.ep = NO_SQUARE;
        }
        if next.side == Color::Black {
            next.fullmove = next.fullmove.saturating_add(1);
        }
        next.side = next.side.flip();
        next.hash ^= ZOBRIST.side;
        next.halfmove = next.halfmove.saturating_add(1);
        next
    }

    /// Does `color` have anything besides its king and pawns?
    #[inline]
    pub fn has_non_pawn_material(&self, color: Color) -> bool {
        let pawns_and_king = self.by_type[PieceType::Pawn.idx()] | self.by_type[PieceType::King.idx()];
        self.by_color[color.idx()] & !pawns_and_king != 0
    }

    /// Works the hash out from scratch. `make_move` keeps the hash up to date
    /// step by step; the tests use this to check that the two always agree.
    pub fn compute_hash(&self) -> u64 {
        let mut hash = 0u64;
        for sq in 0..64u8 {
            if let Some((color, pt)) = self.piece_on(sq) {
                hash ^= ZOBRIST.pieces[color.idx()][pt.idx()][sq as usize];
            }
        }
        if self.side == Color::Black {
            hash ^= ZOBRIST.side;
        }
        hash ^= ZOBRIST.castling[self.castling as usize];
        if self.ep != NO_SQUARE {
            hash ^= ZOBRIST.ep_file[file_of(self.ep) as usize];
        }
        hash
    }

    /// True when neither side has enough pieces left to ever give checkmate:
    /// king against king, king and one knight or bishop against king, or only
    /// bishops that all stand on the same colour of square.
    pub fn is_insufficient_material(&self) -> bool {
        let heavy = self.by_type[PieceType::Pawn.idx()]
            | self.by_type[PieceType::Rook.idx()]
            | self.by_type[PieceType::Queen.idx()];
        if heavy != 0 {
            return false;
        }
        let knights = self.by_type[PieceType::Knight.idx()];
        let bishops = self.by_type[PieceType::Bishop.idx()];
        if (knights | bishops).count_ones() <= 1 {
            return true;
        }
        if knights == 0 {
            return bishops & DARK_SQUARES == 0 || bishops & !DARK_SQUARES == 0;
        }
        false
    }

    /// Reads a position written in FEN (Forsyth-Edwards Notation), the standard
    /// one-line text format for chess positions. Example, the start position:
    ///
    /// `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1`
    ///
    /// The six parts are: piece placement (rank 8 first), side to move,
    /// castling rights, en passant square, half-move clock, move number.
    pub fn from_fen(fen: &str) -> Result<Position, String> {
        let parts: Vec<&str> = fen.split_whitespace().collect();
        if parts.len() < 4 {
            return Err(format!("FEN needs at least 4 parts, found {}", parts.len()));
        }

        let mut pos = Position::empty();

        let ranks: Vec<&str> = parts[0].split('/').collect();
        if ranks.len() != 8 {
            return Err(format!("FEN board needs 8 ranks, found {}", ranks.len()));
        }
        for (i, rank_text) in ranks.iter().enumerate() {
            let rank = 7 - i as u8;
            let mut file = 0u8;
            for c in rank_text.chars() {
                if let Some(empty) = c.to_digit(10) {
                    if empty == 0 || empty > 8 {
                        return Err(format!("bad empty-square count '{c}' in FEN"));
                    }
                    file += empty as u8;
                } else {
                    let pt = PieceType::from_char(c)
                        .ok_or_else(|| format!("unknown piece letter '{c}' in FEN"))?;
                    if file >= 8 {
                        return Err(format!("rank {} of the FEN is too long", rank + 1));
                    }
                    let color = if c.is_ascii_uppercase() { Color::White } else { Color::Black };
                    pos.add_piece(color, pt, make_square(file, rank));
                    file += 1;
                }
                if file > 8 {
                    return Err(format!("rank {} of the FEN is too long", rank + 1));
                }
            }
            if file != 8 {
                return Err(format!("rank {} of the FEN is too short", rank + 1));
            }
        }

        for color in [Color::White, Color::Black] {
            if pos.pieces(color, PieceType::King).count_ones() != 1 {
                return Err(String::from("each side needs exactly one king"));
            }
        }
        if pos.by_type[PieceType::Pawn.idx()] & (RANK_1 | RANK_8) != 0 {
            return Err(String::from("pawns cannot stand on the first or last rank"));
        }
        // No real game can have more material than this: 8 pawns, and extra
        // queens, rooks, bishops or knights only by promoting a pawn. Refusing
        // anything beyond it also guarantees the move list can never overflow.
        for color in [Color::White, Color::Black] {
            let count = |pt: PieceType| pos.pieces(color, pt).count_ones() as i32;
            let pawns = count(PieceType::Pawn);
            let promoted = (count(PieceType::Queen) - 1).max(0)
                + (count(PieceType::Rook) - 2).max(0)
                + (count(PieceType::Bishop) - 2).max(0)
                + (count(PieceType::Knight) - 2).max(0);
            if pawns > 8 || pawns + promoted > 8 {
                return Err(String::from("one side has more pieces than is possible in a real game"));
            }
        }

        pos.side = match parts[1] {
            "w" => Color::White,
            "b" => Color::Black,
            other => return Err(format!("side to move must be 'w' or 'b', found '{other}'")),
        };

        if parts[2] != "-" {
            for c in parts[2].chars() {
                // A castling right only counts if the king and rook are still
                // on their home squares. Anything else is quietly dropped.
                let (right, color, king_sq, rook_sq) = match c {
                    'K' => (CASTLE_WK, Color::White, E1, H1),
                    'Q' => (CASTLE_WQ, Color::White, E1, A1),
                    'k' => (CASTLE_BK, Color::Black, E8, H8),
                    'q' => (CASTLE_BQ, Color::Black, E8, A8),
                    other => return Err(format!("unknown castling letter '{other}' in FEN")),
                };
                if pos.piece_on(king_sq) == Some((color, PieceType::King))
                    && pos.piece_on(rook_sq) == Some((color, PieceType::Rook))
                {
                    pos.castling |= right;
                }
            }
        }

        if parts[3] != "-" {
            let ep_sq = parse_square(parts[3])
                .ok_or_else(|| format!("bad en passant square '{}' in FEN", parts[3]))?;
            // Keep it only if it is a real en passant chance: the right rank,
            // the enemy pawn that just moved is there, the square is empty,
            // and one of our pawns can capture onto it.
            let us = pos.side;
            let them = us.flip();
            let (wanted_rank, pawn_sq) = if us == Color::White {
                (5, ep_sq.wrapping_sub(8))
            } else {
                (2, ep_sq + 8)
            };
            if rank_of(ep_sq) == wanted_rank
                && pos.piece_on(pawn_sq) == Some((them, PieceType::Pawn))
                && pos.piece_on(ep_sq).is_none()
                && PAWN_ATTACKS[them.idx()][ep_sq as usize] & pos.pieces(us, PieceType::Pawn) != 0
            {
                pos.ep = ep_sq;
            }
        }

        // Absurdly large counters are capped rather than rejected.
        pos.halfmove = match parts.get(4) {
            Some(text) => text
                .parse::<u32>()
                .map_err(|_| format!("bad half-move clock '{text}' in FEN"))?
                .min(1_000) as u16,
            None => 0,
        };
        pos.fullmove = match parts.get(5) {
            Some(text) => text
                .parse::<u32>()
                .map_err(|_| format!("bad move number '{text}' in FEN"))?
                .clamp(1, 10_000) as u16,
            None => 1,
        };

        // The side that just moved must not have left its own king in check.
        let waiting = pos.side.flip();
        if pos.is_square_attacked(pos.king_square(waiting), pos.side) {
            return Err(String::from("the side that is not to move is in check"));
        }

        // Same rule as in `make_move`: keep the en passant square only if a
        // capture there is fully legal.
        if pos.ep != NO_SQUARE && !pos.has_legal_en_passant() {
            pos.ep = NO_SQUARE;
        }

        pos.hash = pos.compute_hash();
        Ok(pos)
    }

    /// Writes this position as FEN text.
    pub fn to_fen(&self) -> String {
        let mut fen = String::new();
        for rank in (0..8u8).rev() {
            let mut empty = 0;
            for file in 0..8u8 {
                match self.piece_on(make_square(file, rank)) {
                    None => empty += 1,
                    Some((color, pt)) => {
                        if empty > 0 {
                            fen.push_str(&empty.to_string());
                            empty = 0;
                        }
                        let c = pt.to_char();
                        fen.push(if color == Color::White { c.to_ascii_uppercase() } else { c });
                    }
                }
            }
            if empty > 0 {
                fen.push_str(&empty.to_string());
            }
            if rank > 0 {
                fen.push('/');
            }
        }

        fen.push(' ');
        fen.push(if self.side == Color::White { 'w' } else { 'b' });

        fen.push(' ');
        if self.castling == 0 {
            fen.push('-');
        } else {
            for (right, letter) in
                [(CASTLE_WK, 'K'), (CASTLE_WQ, 'Q'), (CASTLE_BK, 'k'), (CASTLE_BQ, 'q')]
            {
                if self.castling & right != 0 {
                    fen.push(letter);
                }
            }
        }

        fen.push(' ');
        if self.ep == NO_SQUARE {
            fen.push('-');
        } else {
            fen.push_str(&square_name(self.ep));
        }

        fen.push_str(&format!(" {} {}", self.halfmove, self.fullmove));
        fen
    }

    /// A simple text drawing of the board, for debugging.
    pub fn diagram(&self) -> String {
        let mut text = String::new();
        for rank in (0..8u8).rev() {
            text.push((b'1' + rank) as char);
            text.push(' ');
            for file in 0..8u8 {
                let c = match self.piece_on(make_square(file, rank)) {
                    None => '.',
                    Some((Color::White, pt)) => pt.to_char().to_ascii_uppercase(),
                    Some((Color::Black, pt)) => pt.to_char(),
                };
                text.push(' ');
                text.push(c);
            }
            text.push('\n');
        }
        text.push_str("   a b c d e f g h\n");
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_position_round_trips_through_fen() {
        let pos = Position::startpos();
        assert_eq!(pos.to_fen(), START_FEN);
        assert_eq!(pos.occupancy().count_ones(), 32);
        assert_eq!(pos.hash(), pos.compute_hash());
    }

    #[test]
    fn fen_round_trips() {
        let fens = [
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "rnbqkbnr/ppp1p1pp/8/3pPp2/8/8/PPPP1PPP/RNBQKBNR w KQkq f6 0 3",
            "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
        ];
        for fen in fens {
            assert_eq!(Position::from_fen(fen).unwrap().to_fen(), fen);
        }
    }

    #[test]
    fn en_passant_square_is_dropped_when_no_pawn_can_capture() {
        // After 1.e4 no black pawn can capture on e3, so the square is not kept.
        let pos = Position::from_fen("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1")
            .unwrap();
        assert_eq!(pos.ep_square(), NO_SQUARE);
    }

    #[test]
    fn bad_fens_are_rejected_not_crashed_on() {
        let bad = [
            "",
            "hello",
            "8/8/8/8/8/8/8/8 w - - 0 1",                                   // no kings
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR x KQkq - 0 1",    // bad side
            "rnbqkbnr/pppppppp/9/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",    // bad digit
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBN w KQkq - 0 1",     // short rank
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP w KQkq - 0 1",             // 7 ranks
            "4k3/8/8/8/8/8/8/4K2P w - - 0 1",                              // pawn on rank 1
            "4k3/8/8/8/8/8/4R3/4K3 w - - 0 1",                             // side not to move in check
        ];
        for fen in bad {
            assert!(Position::from_fen(fen).is_err(), "should reject: {fen}");
        }
    }

    #[test]
    fn a_pass_counts_as_a_move() {
        // The move number goes up after a move by Black, and only then.
        for (fen, number_after_passing) in [
            ("4k3/8/8/8/8/8/4P3/4K3 w - - 3 20", 20),
            ("4k3/8/8/8/8/8/4P3/4K3 b - - 3 20", 21),
        ] {
            let pos = Position::from_fen(fen).unwrap();
            assert_eq!(pos.play_null().fullmove_number(), number_after_passing, "{fen}");
            assert_eq!(pos.play_null().halfmove_clock(), 4, "{fen}");
        }
    }

    #[test]
    fn passing_keeps_the_hash_correct() {
        for fen in [
            START_FEN,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            // An en passant capture is available here; passing gives it up.
            "4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1",
        ] {
            let pos = Position::from_fen(fen).unwrap();
            let passed = pos.play_null();
            assert_eq!(passed.hash(), passed.compute_hash(), "{fen}");
            assert_eq!(passed.side_to_move(), pos.side_to_move().flip());
            assert_eq!(passed.ep_square(), NO_SQUARE);
            assert_eq!(passed.occupancy(), pos.occupancy());
            // Passing twice gets back to the same position, unless an en
            // passant chance was given up on the way.
            if pos.ep_square() == NO_SQUARE {
                assert_eq!(passed.play_null().hash(), pos.hash(), "{fen}");
            }
        }
    }

    #[test]
    fn non_pawn_material_is_counted_per_side() {
        let pos = Position::from_fen("4k3/pppp4/8/8/8/8/PPPP4/R3K3 w - - 0 1").unwrap();
        assert!(pos.has_non_pawn_material(Color::White));
        assert!(!pos.has_non_pawn_material(Color::Black));
    }

    #[test]
    fn impossible_amounts_of_material_are_rejected() {
        let bad = [
            "knQ1QQQQ/ppQ4Q/QQ5Q/3Q3Q/Q6Q/Q6Q/Q6Q/1QQQQQQK w - - 0 1", // dozens of queens
            "4k3/pppppppp/p7/8/8/8/8/4K3 w - - 0 1",                   // nine pawns
            "4k3/8/8/8/8/8/PPPPPPPP/QQ2K3 w - - 0 1",                  // 8 pawns and 2 queens
        ];
        for fen in bad {
            assert!(Position::from_fen(fen).is_err(), "should reject: {fen}");
        }
        // Nine queens is possible (all eight pawns promoted).
        assert!(Position::from_fen("qqqqqqqq/q7/8/8/8/8/8/4K2k w - - 0 1").is_ok());
    }

    #[test]
    fn huge_move_counters_are_capped_not_crashed_on() {
        let pos = Position::from_fen("4k3/8/8/8/8/8/8/R3K3 w - - 65535 65535").unwrap();
        assert!(pos.halfmove_clock() <= 1_000);
        let a1 = A1;
        let next = pos.play(Move::new(a1, a1 + 8, FLAG_QUIET)).unwrap();
        assert!(next.halfmove_clock() >= pos.halfmove_clock());
    }

    #[test]
    fn en_passant_square_is_dropped_when_the_capture_would_be_illegal() {
        // After e2-e4 the black pawn on d4 stands next to it, but capturing
        // en passant would open the d-file onto Black's own king. So there is
        // no real en passant chance, and the square must not be recorded.
        let before = Position::from_fen("3k4/8/8/8/3p4/8/4P3/3RK3 w - - 0 1").unwrap();
        let e2 = parse_square("e2").unwrap();
        let e4 = parse_square("e4").unwrap();
        let after = before.play(Move::new(e2, e4, FLAG_DOUBLE_PUSH)).unwrap();
        assert_eq!(after.ep_square(), NO_SQUARE);
        assert_eq!(after.hash(), after.compute_hash());
        // Reading the same position from text agrees, even if the text claims e3.
        let read = Position::from_fen("3k4/8/8/8/3pP3/8/8/3RK3 b - e3 0 1").unwrap();
        assert_eq!(read.ep_square(), NO_SQUARE);
        assert_eq!(read.hash(), after.hash());
    }

    #[test]
    fn en_passant_square_is_kept_when_the_capture_is_legal() {
        let before = Position::from_fen("4k3/8/8/8/3p4/8/4P3/4K3 w - - 0 1").unwrap();
        let e2 = parse_square("e2").unwrap();
        let e4 = parse_square("e4").unwrap();
        let after = before.play(Move::new(e2, e4, FLAG_DOUBLE_PUSH)).unwrap();
        assert_eq!(after.ep_square(), parse_square("e3").unwrap());
        assert_eq!(after.hash(), after.compute_hash());
    }

    /// The obvious way to see whether a move is legal: make it, then look
    /// whether the mover's king can be taken.
    fn is_legal_once_made(pos: &Position, mv: Move) -> bool {
        let mut next = *pos;
        next.make_move(mv);
        !next.is_square_attacked(next.king_square(pos.side), next.side)
    }

    /// Checks every pseudo-legal move here and up to `depth` moves later.
    /// Returns how many (legal, illegal) moves there were.
    fn check_legality(pos: &Position, depth: u32) -> (u32, u32) {
        let (mut legal, mut illegal) = (0, 0);
        let mut list = MoveList::new();
        crate::movegen::generate_pseudo_legal(pos, &mut list, false);
        for mv in list.iter() {
            let next = pos.play(mv);
            assert_eq!(next.is_some(), is_legal_once_made(pos, mv), "{mv} in {}", pos.to_fen());
            match next {
                None => illegal += 1,
                Some(next) if depth > 0 => {
                    let below = check_legality(&next, depth - 1);
                    legal += 1 + below.0;
                    illegal += below.1;
                }
                Some(_) => legal += 1,
            }
        }
        (legal, illegal)
    }

    #[test]
    fn asking_before_the_move_agrees_with_making_it_and_looking() {
        for fen in [
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", // pins along the ranks
            "8/8/8/K2pP2r/8/8/8/4k3 w - d6 0 1",         // en passant would open the rank
            "8/8/8/8/k2Pp2R/8/8/4K3 b - d3 0 1",         // the same for Black
            "4k3/8/8/8/1b5r/8/8/R3K2R w KQ - 0 1",       // in check from a bishop
            "R3k2r/8/8/1B6/8/8/8/4K3 b k - 0 1",         // in check twice at once
        ] {
            let (legal, illegal) = check_legality(&Position::from_fen(fen).unwrap(), 2);
            assert!(legal > 0 && illegal > 0, "nothing to learn from {fen}");
        }
    }

    /// The slow and obvious way to find the attackers of a square: go to every
    /// piece in turn and look whether the square is among those it attacks.
    fn attackers_one_by_one(pos: &Position, target: Square) -> Bitboard {
        let occupied = pos.occupancy();
        let mut attackers = 0;
        for sq in 0..64u8 {
            let Some((color, pt)) = pos.piece_on(sq) else { continue };
            let reach = match pt {
                PieceType::Pawn => PAWN_ATTACKS[color.idx()][sq as usize],
                PieceType::Knight => KNIGHT_ATTACKS[sq as usize],
                PieceType::Bishop => bishop_attacks(sq, occupied),
                PieceType::Rook => rook_attacks(sq, occupied),
                PieceType::Queen => queen_attacks(sq, occupied),
                PieceType::King => KING_ATTACKS[sq as usize],
            };
            if reach & bit(target) != 0 {
                attackers |= bit(sq);
            }
        }
        attackers
    }

    #[test]
    fn attackers_agree_with_asking_every_piece() {
        for fen in [
            START_FEN,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
        ] {
            let start = Position::from_fen(fen).unwrap();
            // The position itself, and every position one move later.
            let mut positions = vec![start];
            positions.extend(crate::movegen::legal_moves(&start).iter().filter_map(|mv| start.play(mv)));
            for pos in positions {
                for sq in 0..64u8 {
                    let expected = attackers_one_by_one(&pos, sq);
                    assert_eq!(pos.attackers_to(sq, pos.occupancy()), expected, "square {sq} of {}", pos.to_fen());
                    for color in [Color::White, Color::Black] {
                        let attacked = expected & pos.color_bb(color) != 0;
                        assert_eq!(pos.is_square_attacked(sq, color), attacked, "square {sq} of {}", pos.to_fen());
                    }
                }
            }
        }
    }

    #[test]
    fn castling_rights_need_king_and_rook_at_home() {
        let pos = Position::from_fen("4k3/8/8/8/8/8/8/4K3 w KQkq - 0 1").unwrap();
        assert_eq!(pos.castling_rights(), 0);
    }

    #[test]
    fn insufficient_material_cases() {
        let draw = [
            "4k3/8/8/8/8/8/8/4K3 w - - 0 1",       // king v king
            "4k3/8/8/8/8/8/8/4KN2 w - - 0 1",      // king + knight v king
            "4k3/8/8/8/8/8/8/4KB2 w - - 0 1",      // king + bishop v king
            "4kb2/8/8/8/8/8/8/2B1K3 w - - 0 1",    // bishops on the same colour
        ];
        for fen in draw {
            assert!(Position::from_fen(fen).unwrap().is_insufficient_material(), "{fen}");
        }
        let not_draw = [
            "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1",     // a pawn can promote
            "4k3/8/8/8/8/8/8/3QK3 w - - 0 1",      // queen
            "4k3/8/8/8/8/8/8/3NKN2 w - - 0 1",     // two knights: mate is possible
            "4kb2/8/8/8/8/8/8/3BK3 w - - 0 1",     // bishops on opposite colours
            "4kn2/8/8/8/8/8/8/3BK3 w - - 0 1",     // bishop v knight
        ];
        for fen in not_draw {
            assert!(!Position::from_fen(fen).unwrap().is_insufficient_material(), "{fen}");
        }
    }
}
