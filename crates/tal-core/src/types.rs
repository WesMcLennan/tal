//! Basic chess types: colours, piece kinds, squares and moves.

use core::fmt;

/// The side a piece belongs to, or the side whose turn it is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Color {
    White = 0,
    Black = 1,
}

impl Color {
    /// The other side.
    #[inline]
    pub const fn flip(self) -> Color {
        match self {
            Color::White => Color::Black,
            Color::Black => Color::White,
        }
    }

    /// 0 for White, 1 for Black. Used to index tables.
    #[inline]
    pub const fn idx(self) -> usize {
        self as usize
    }
}

/// The six kinds of chess piece.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PieceType {
    Pawn = 0,
    Knight = 1,
    Bishop = 2,
    Rook = 3,
    Queen = 4,
    King = 5,
}

impl PieceType {
    pub const ALL: [PieceType; 6] = [
        PieceType::Pawn,
        PieceType::Knight,
        PieceType::Bishop,
        PieceType::Rook,
        PieceType::Queen,
        PieceType::King,
    ];

    /// 0 (pawn) to 5 (king). Used to index tables.
    #[inline]
    pub const fn idx(self) -> usize {
        self as usize
    }

    /// Reads a piece letter such as 'n' or 'Q'. Upper or lower case both work.
    pub fn from_char(c: char) -> Option<PieceType> {
        match c.to_ascii_lowercase() {
            'p' => Some(PieceType::Pawn),
            'n' => Some(PieceType::Knight),
            'b' => Some(PieceType::Bishop),
            'r' => Some(PieceType::Rook),
            'q' => Some(PieceType::Queen),
            'k' => Some(PieceType::King),
            _ => None,
        }
    }

    /// The lower-case letter for this piece.
    pub const fn to_char(self) -> char {
        match self {
            PieceType::Pawn => 'p',
            PieceType::Knight => 'n',
            PieceType::Bishop => 'b',
            PieceType::Rook => 'r',
            PieceType::Queen => 'q',
            PieceType::King => 'k',
        }
    }
}

/// A square, numbered 0 to 63: a1 = 0, b1 = 1, ... h1 = 7, a2 = 8, ... h8 = 63.
pub type Square = u8;

/// Stands for "no square", for example when there is no en passant square.
pub const NO_SQUARE: Square = 64;

pub const A1: Square = 0;
pub const B1: Square = 1;
pub const C1: Square = 2;
pub const D1: Square = 3;
pub const E1: Square = 4;
pub const F1: Square = 5;
pub const G1: Square = 6;
pub const H1: Square = 7;
pub const A8: Square = 56;
pub const B8: Square = 57;
pub const C8: Square = 58;
pub const D8: Square = 59;
pub const E8: Square = 60;
pub const F8: Square = 61;
pub const G8: Square = 62;
pub const H8: Square = 63;

/// Column of a square: 0 = a-file ... 7 = h-file.
#[inline]
pub const fn file_of(sq: Square) -> u8 {
    sq & 7
}

/// Row of a square: 0 = first rank ... 7 = eighth rank.
#[inline]
pub const fn rank_of(sq: Square) -> u8 {
    sq >> 3
}

#[inline]
pub const fn make_square(file: u8, rank: u8) -> Square {
    rank * 8 + file
}

/// "e4"-style name of a square.
pub fn square_name(sq: Square) -> String {
    let mut name = String::with_capacity(2);
    name.push((b'a' + file_of(sq)) as char);
    name.push((b'1' + rank_of(sq)) as char);
    name
}

/// Reads an "e4"-style square name.
pub fn parse_square(text: &str) -> Option<Square> {
    let bytes = text.as_bytes();
    if bytes.len() != 2 {
        return None;
    }
    let file = bytes[0].wrapping_sub(b'a');
    let rank = bytes[1].wrapping_sub(b'1');
    if file < 8 && rank < 8 {
        Some(make_square(file, rank))
    } else {
        None
    }
}

/// How a piece is stored in the board array: colour in bit 3, kind in bits 0-2.
pub const NO_PIECE: u8 = 0xFF;

#[inline]
pub const fn piece_code(color: Color, pt: PieceType) -> u8 {
    ((color as u8) << 3) | pt as u8
}

// The "flag" part of a move says what kind of move it is.
pub const FLAG_QUIET: u16 = 0;
pub const FLAG_DOUBLE_PUSH: u16 = 1;
pub const FLAG_KING_CASTLE: u16 = 2;
pub const FLAG_QUEEN_CASTLE: u16 = 3;
pub const FLAG_CAPTURE: u16 = 4;
pub const FLAG_EN_PASSANT: u16 = 5;
pub const FLAG_PROMO_KNIGHT: u16 = 8;
pub const FLAG_PROMO_BISHOP: u16 = 9;
pub const FLAG_PROMO_ROOK: u16 = 10;
pub const FLAG_PROMO_QUEEN: u16 = 11;
// Promotion that also captures = promotion flag + capture bit (12 to 15).

/// One chess move, packed into 16 bits:
/// bits 0-5 = from square, bits 6-11 = to square, bits 12-15 = flag.
///
/// Packing moves small matters because the search stores millions of them.
#[derive(Copy, Clone, PartialEq, Eq)]
pub struct Move(u16);

impl Move {
    /// A placeholder meaning "no move". (a1 to a1 is never a real move.)
    pub const NULL: Move = Move(0);

    #[inline]
    pub const fn new(from: Square, to: Square, flag: u16) -> Move {
        Move((from as u16) | ((to as u16) << 6) | (flag << 12))
    }

    #[inline]
    pub const fn from(self) -> Square {
        (self.0 & 63) as Square
    }

    #[inline]
    pub const fn to(self) -> Square {
        ((self.0 >> 6) & 63) as Square
    }

    #[inline]
    pub const fn flag(self) -> u16 {
        self.0 >> 12
    }

    #[inline]
    pub const fn is_null(self) -> bool {
        self.0 == 0
    }

    /// True for normal captures, en passant and capturing promotions.
    #[inline]
    pub const fn is_capture(self) -> bool {
        self.flag() & FLAG_CAPTURE != 0
    }

    #[inline]
    pub const fn is_promotion(self) -> bool {
        self.flag() & 8 != 0
    }

    #[inline]
    pub const fn is_en_passant(self) -> bool {
        self.flag() == FLAG_EN_PASSANT
    }

    /// The piece a pawn turns into, if this move is a promotion.
    #[inline]
    pub const fn promotion_piece(self) -> Option<PieceType> {
        if !self.is_promotion() {
            return None;
        }
        Some(match self.flag() & 3 {
            0 => PieceType::Knight,
            1 => PieceType::Bishop,
            2 => PieceType::Rook,
            _ => PieceType::Queen,
        })
    }

    /// The raw 16 bits, for storing a move compactly.
    #[inline]
    pub const fn raw(self) -> u16 {
        self.0
    }

    /// The move as chess apps write it: "e2e4", or "e7e8q" for a promotion.
    pub fn to_uci(self) -> String {
        if self.is_null() {
            return String::from("0000");
        }
        let mut text = square_name(self.from());
        text.push_str(&square_name(self.to()));
        if let Some(pt) = self.promotion_piece() {
            text.push(pt.to_char());
        }
        text
    }
}

impl fmt::Display for Move {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_uci())
    }
}

impl fmt::Debug for Move {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_uci())
    }
}

/// A fixed-size list of moves. No chess position has more than 218 legal
/// moves, so 256 slots is always enough and we never need to ask the
/// operating system for memory while searching.
#[derive(Clone)]
pub struct MoveList {
    moves: [Move; 256],
    len: usize,
}

impl MoveList {
    #[inline]
    pub const fn new() -> MoveList {
        MoveList { moves: [Move::NULL; 256], len: 0 }
    }

    #[inline]
    pub fn push(&mut self, mv: Move) {
        // Positions are checked when they are read in, so the list cannot
        // really fill up. The guard means that even if it somehow did, the
        // engine would drop a move rather than crash.
        debug_assert!(self.len < self.moves.len(), "move list overflow");
        if self.len < self.moves.len() {
            self.moves[self.len] = mv;
            self.len += 1;
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn get(&self, i: usize) -> Move {
        self.moves[i]
    }

    #[inline]
    pub fn swap(&mut self, a: usize, b: usize) {
        self.moves.swap(a, b);
    }

    #[inline]
    pub fn as_slice(&self) -> &[Move] {
        &self.moves[..self.len]
    }

    pub fn iter(&self) -> impl Iterator<Item = Move> + '_ {
        self.as_slice().iter().copied()
    }

    pub fn contains(&self, mv: Move) -> bool {
        self.as_slice().contains(&mv)
    }
}

impl Default for MoveList {
    fn default() -> Self {
        MoveList::new()
    }
}

/// Adds many moves to a `MoveList`, faster than `MoveList::push` would.
///
/// It keeps its own count of the moves and hands it to the list at the end,
/// in `finish`. A number that only this code can see stays inside the
/// processor. `push` has to store the count in memory and fetch it again for
/// every single move.
pub struct MoveWriter<'a> {
    list: &'a mut MoveList,
    len: usize,
}

impl<'a> MoveWriter<'a> {
    /// Starts after the moves that are already in the list.
    #[inline]
    pub fn new(list: &'a mut MoveList) -> MoveWriter<'a> {
        let len = list.len;
        MoveWriter { list, len }
    }

    #[inline(always)]
    pub fn push(&mut self, mv: Move) {
        self.push_if(true, mv);
    }

    /// Adds the move only if `real` is true.
    ///
    /// It writes the move into the next free slot either way, and moves on to
    /// the next slot only if the move is real. Otherwise the next move simply
    /// overwrites it. Writing one move too many costs next to nothing. Asking
    /// first would cost more, because the processor has to guess the answer.
    #[inline(always)]
    pub fn push_if(&mut self, real: bool, mv: Move) {
        // As in `MoveList::push`: a full list drops moves instead of crashing.
        debug_assert!(!real || self.len < self.list.moves.len(), "move list overflow");
        if let Some(slot) = self.list.moves.get_mut(self.len) {
            *slot = mv;
            self.len += usize::from(real);
        }
    }

    /// Tells the list how many moves it now has. Without this the moves that
    /// were added do not count.
    #[inline]
    pub fn finish(self) {
        self.list.len = self.len;
    }
}
