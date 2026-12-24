//! Tests of the small form of the network file (`docs/phase2-design.md`, 3.5).
//!
//! The claim to prove is that a small file holds **the same network** as the big
//! one. That has an exact meaning here: every number that a position can ever
//! use is the same, so every position gets the same score. The only thing that
//! is not kept are the rows for pawns on the first and last rank, and there is
//! no position with such a pawn.
//!
//! The other half of the tests damages files. A file with a mistake in it must
//! be refused, never read as some other network. Most kinds of damage are caught
//! by the checksum. To see that the other checks work too, those files get a new
//! checksum that fits (`repaired`).

use std::collections::BTreeSet;
use std::path::Path;

use tal_core::eval::Evaluator;
use tal_core::movegen::legal_moves;
use tal_core::net_eval::NetEval;
use tal_core::nnue::{
    can_be_on, checksum, feature_index, FileForm, Network, FILE_BYTES, HEADER_BYTES, HIDDEN, INPUTS,
    LONGEST_FILE_BYTES, SMALL_FILE_BYTES,
};
use tal_core::position::{Position, START_FEN};
use tal_core::types::{Color, PieceType};

/// The networks in `nets/`, with the size of the small file of each. (The sizes
/// were worked out separately, from the big files.)
const NETWORKS: [(&str, usize); 2] = [("tal-r1-a1", 95_420), ("tal-r2-a2", 97_102)];

fn network(name: &str) -> Network {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nets").join(format!("{name}.talnet"));
    let file = std::fs::read(&path).unwrap_or_else(|problem| panic!("{}: {problem}", path.display()));
    let net = Network::from_bytes(&file).unwrap();
    assert_eq!(net.to_bytes(), file, "the big form is written as it was read");
    net
}

/// A small random-number generator (splitmix64, published by Sebastiano Vigna),
/// so that the tests use arbitrary but repeatable numbers.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }

    /// A whole number from `-largest` to `largest`.
    fn number(&mut self, largest: i16) -> i16 {
        (self.below(2 * largest as usize + 1) as i32 - i32::from(largest)) as i16
    }
}

/// A network of arbitrary numbers from `-largest` to `largest`. With 100 all of
/// them fit into one byte. With 1,000 seven out of eight do not.
fn random_network(seed: u64, largest: i16) -> Network {
    let mut rng = Rng(seed);
    let mut net = Network::zeroed();
    for weight in net.feature_weights.iter_mut().flatten() {
        *weight = rng.number(largest);
    }
    for bias in net.feature_bias.iter_mut() {
        *bias = rng.number(largest.min(700));
    }
    for weight in net.output_weights.iter_mut().flatten() {
        *weight = rng.number(largest);
    }
    net.output_bias = i32::from(rng.number(5_000));
    net
}

/// The inputs that a position can switch on. Worked out from the pieces: every
/// kind of piece on every square, as both sides see it, but no pawn on the first
/// or last rank.
fn inputs_in_use() -> BTreeSet<usize> {
    let mut inputs = BTreeSet::new();
    for view in [Color::White, Color::Black] {
        for color in [Color::White, Color::Black] {
            for kind in PieceType::ALL {
                let squares = if kind == PieceType::Pawn { 8..56 } else { 0..64 };
                inputs.extend(squares.map(|sq| feature_index(view, color, kind, sq)));
            }
        }
    }
    inputs
}

/// Every number that a position can use, in the order in which a file has them.
fn numbers_in_use(net: &Network) -> Vec<i16> {
    let mut numbers = Vec::new();
    for input in inputs_in_use() {
        numbers.extend(net.feature_weights[input]);
    }
    numbers.extend(net.feature_bias);
    numbers.extend(net.output_weights.as_flattened());
    numbers
}

/// Takes a small file apart without the engine's reader, line by line as the
/// table in the design says. Returns the numbers and the output's starting value.
fn read_by_hand(file: &[u8]) -> (Vec<i16>, i32) {
    let end = file.len() - 8;
    assert_eq!(&file[..8], b"TALNET02");
    let header: Vec<u32> = file[8..32].chunks(4).map(|four| u32::from_le_bytes(four.try_into().unwrap())).collect();
    assert_eq!(header, [768, 128, 1, 255, 64, 400]);
    let list_at = 32 + 736 * 128 + 128 + 2 * 128 + 4;
    let mut list = file[list_at..end].chunks(2).map(|two| i16::from_le_bytes(two.try_into().unwrap()));
    let numbers = file[32..list_at - 4]
        .iter()
        .map(|byte| if *byte == 0x80 { list.next().expect("a mark without a number") } else { i16::from(*byte as i8) })
        .collect();
    assert_eq!(list.next(), None, "a number without a mark");
    assert_eq!(file[end..], checksum(&file[..end]).to_le_bytes());
    (numbers, i32::from_le_bytes(file[list_at - 4..list_at].try_into().unwrap()))
}

/// Puts a network into the small form, writes it, reads it back, and makes sure
/// that nothing a position can use has changed. Returns the file.
fn small_file(net: &Network) -> Vec<u8> {
    let small = net.in_small_form();
    let file = small.to_bytes();
    let back = Network::from_bytes(&file).expect("a file written by Tal is accepted");
    assert_eq!(back, small);
    assert_eq!(back.to_bytes(), file);
    assert_eq!((net.file_form(), back.file_form()), (FileForm::Big, FileForm::Small));

    let used = numbers_in_use(net);
    assert_eq!(used.len(), 94_592);
    assert_eq!(numbers_in_use(&back), used);
    assert_eq!(back.output_bias, net.output_bias);
    assert_eq!(read_by_hand(&file), (used.clone(), net.output_bias));
    // The rows that are left out are read as zero.
    let in_use = inputs_in_use();
    for input in (0..INPUTS).filter(|input| !in_use.contains(input)) {
        assert_eq!(back.feature_weights[input], [0; HIDDEN]);
    }

    let in_the_list = used.iter().filter(|number| !(-127..=127).contains(*number)).count();
    assert_eq!(file.len(), SMALL_FILE_BYTES + 2 * in_the_list);
    file
}

// ---- The same network ----

#[test]
fn the_rows_that_are_left_out_are_the_ones_no_position_can_use() {
    let in_use = inputs_in_use();
    for input in 0..INPUTS {
        assert_eq!(can_be_on(input), in_use.contains(&input), "input {input}");
        assert!(FileForm::Big.has_row(input));
        assert_eq!(FileForm::Small.has_row(input), can_be_on(input));
    }
    assert_eq!(INPUTS - in_use.len(), 32);

    // And there really is no way to set up a position with such a pawn.
    let empty = |count: usize| if count == 0 { String::new() } else { count.to_string() };
    for file in 0..8 {
        for pawn in ['P', 'p'] {
            let rank = format!("{}{pawn}{}", empty(file), empty(7 - file));
            for board in [format!("{rank}/8/3k4/8/3K4/8/8/8"), format!("8/8/3k4/8/3K4/8/8/{rank}")] {
                let problem = Position::from_fen(&format!("{board} w - - 0 1")).unwrap_err();
                assert!(problem.contains("pawns cannot stand on the first or last rank"), "{board}: {problem}");
            }
        }
    }
}

#[test]
fn the_networks_of_this_project_are_the_same_in_the_small_form() {
    for (name, bytes) in NETWORKS {
        let file = small_file(&network(name));
        assert_eq!(file.len(), bytes, "{name}");
        assert!(file.len() * 2 < FILE_BYTES, "{name}");
    }
}

#[test]
fn any_network_is_the_same_in_the_small_form() {
    // From a list with nothing in it to one with nearly every number.
    for (seed, largest) in [(1, 100), (2, 127), (3, 128), (4, 130), (5, 300), (6, 1_000)] {
        let file = small_file(&random_network(seed, largest));
        assert_eq!(file.len() == SMALL_FILE_BYTES, largest <= 127, "numbers up to {largest}");
    }
    assert_eq!(small_file(&Network::zeroed()).len(), SMALL_FILE_BYTES);
    assert_eq!(SMALL_FILE_BYTES, 94_636);

    // Every number in the list: the longest file there can be.
    let mut large = Network::zeroed();
    large.feature_weights.as_flattened_mut().fill(-128);
    large.feature_bias.fill(128);
    large.output_weights.as_flattened_mut().fill(i16::MIN);
    assert_eq!(small_file(&large).len(), LONGEST_FILE_BYTES);
}

#[test]
fn numbers_on_the_edge_of_one_byte_and_of_two_are_kept() {
    let edges = [-1, 0, 1, 126, 127, 128, 129, -126, -127, -128, -129, 255, 256, -255, -256, 1_000, -1_000];
    let mut net = Network::zeroed();
    for (place, edge) in edges.into_iter().enumerate() {
        net.feature_weights[8][place] = edge; // the first row in use
        net.feature_weights[767][HIDDEN - 1 - place] = edge; // the last one
        net.feature_bias[place] = edge;
    }
    // Only the output weights may be as large as two bytes allow.
    net.output_weights[1][..4].copy_from_slice(&[i16::MAX, i16::MIN, i16::MAX - 1, i16::MIN + 1]);
    net.output_bias = i32::MIN;
    small_file(&net);
}

#[test]
fn a_position_gets_the_same_score_from_either_form() {
    let networks = NETWORKS.map(|(name, _)| network(name)).into_iter().chain([(7, 100), (8, 300)].map(
        |(seed, largest)| random_network(seed, largest),
    ));
    for net in networks {
        let small = Network::from_bytes(&small_file(&net)).unwrap();
        // The fast scoring that is used in play, for the small form only.
        let mut fast = NetEval::new(small.clone()).unwrap();
        let mut rng = Rng(9);
        let (mut scores, mut promotions) = (BTreeSet::new(), 0);
        // Games of random moves. The last two starts have pawns that are about to
        // reach the last rank, where their rows end.
        for fen in [START_FEN, "6k1/PPPP4/8/8/8/8/pppp4/6K1 w - - 0 1", "n1n5/PPPk4/8/8/8/8/4Kppp/5N1N b - - 0 1"] {
            for _ in 0..6 {
                let mut pos = Position::from_fen(fen).unwrap();
                for _ in 0..80 {
                    let score = net.evaluate(&pos);
                    assert_eq!(small.evaluate(&pos), score, "{}", pos.to_fen());
                    assert_eq!(fast.evaluate(&pos), score, "{}", pos.to_fen());
                    scores.insert(score);
                    let moves = legal_moves(&pos);
                    if moves.is_empty() {
                        break;
                    }
                    let mv = moves.as_slice()[rng.below(moves.len())];
                    promotions += u32::from(mv.is_promotion());
                    pos.make_move(mv);
                }
            }
        }
        assert!(scores.len() > 300 && promotions > 10, "{} scores, {promotions} promotions", scores.len());
    }
}

#[test]
fn the_checksum_says_which_file_was_loaded() {
    let last_eight = |file: &[u8]| u64::from_le_bytes(file[file.len() - 8..].try_into().unwrap());
    let mut seen = BTreeSet::new();
    for net in NETWORKS.map(|(name, _)| network(name)).into_iter().chain([random_network(10, 300)]) {
        for file in [net.to_bytes(), net.in_small_form().to_bytes()] {
            // Tal prints this one. It is the one at the end of the file.
            let printed = Network::from_bytes(&file).unwrap().file_checksum();
            assert_eq!(printed, last_eight(&file));
            assert!(seen.insert(printed), "two files with the same checksum");
        }
    }
    // It belongs to the numbers in use. If one changes, so does the checksum.
    let small = random_network(10, 300).in_small_form();
    let mut other = small.clone();
    other.feature_weights[100][0] += 1;
    assert_ne!(small.file_checksum(), other.file_checksum());
}

#[test]
fn a_network_that_is_small_already_stays_as_it_is() {
    let small = random_network(11, 300).in_small_form();
    assert_eq!(small.in_small_form(), small);
}

// ---- Damaged files ----

/// The same bytes with a checksum that fits.
fn repaired(mut file: Vec<u8>) -> Vec<u8> {
    let end = file.len() - 8;
    let sum = checksum(&file[..end]);
    file[end..].copy_from_slice(&sum.to_le_bytes());
    file
}

fn refused(file: &[u8], what: &str) -> String {
    match Network::from_bytes(file) {
        Ok(_) => panic!("accepted: {what}"),
        Err(problem) => problem,
    }
}

/// A small file with about 500 numbers in its list.
fn good_file() -> Vec<u8> {
    let mut net = random_network(12, 127);
    let mut rng = Rng(13);
    for _ in 0..500 {
        net.feature_weights[8 + rng.below(40)][rng.below(HIDDEN)] = 128 + rng.below(600) as i16;
    }
    small_file(&net)
}

/// Where the list of a small file begins.
const LIST: usize = SMALL_FILE_BYTES - 8;

#[test]
fn a_small_file_that_was_cut_off_or_added_to_is_refused() {
    let good = good_file();
    let lengths = (0..good.len()).filter(|length| *length < 50 || length % 997 == 0 || length + 50 > good.len());
    for length in lengths {
        let cut = &good[..length];
        let problem = refused(cut, &format!("the first {length} bytes"));
        let expected = match length {
            0..8 => "wrong first bytes",
            8..SMALL_FILE_BYTES => "must be at least 94636 bytes",
            _ => "damaged",
        };
        assert!(problem.contains(expected), "{length} bytes: {problem}");
        // Whoever cuts a file off could also repair its checksum.
        if length >= SMALL_FILE_BYTES {
            let problem = refused(&repaired(cut.to_vec()), &format!("the first {length} bytes, repaired"));
            assert!(problem.contains("the list has"), "{length} bytes, repaired: {problem}");
        }
    }

    for extra in [&[0][..], &[0, 0], &[200, 0], &[0; 8], &good] {
        let longer = [&good, extra].concat();
        let problem = refused(&longer, "a file with something added");
        assert!(problem.contains("damaged"), "{problem}");
        let problem = refused(&repaired(longer), "a file with something added, repaired");
        assert!(problem.contains("the list has"), "{problem}");
    }
}

#[test]
fn a_changed_byte_is_noticed_wherever_it_is() {
    let good = good_file();
    for place in (0..good.len()).filter(|place| *place < 40 || place % 499 == 0 || place + 40 > good.len()) {
        let mut changed = good.clone();
        changed[place] ^= 1 << (place % 8);
        let problem = refused(&changed, &format!("byte {place} changed"));
        let expected = if place < 8 { "wrong first bytes" } else { "damaged" };
        assert!(problem.contains(expected), "byte {place}: {problem}");
    }
}

#[test]
fn a_list_that_does_not_fit_the_marks_is_refused() {
    let good = good_file();
    let end = good.len() - 8;
    let check = |what: &str, change: &dyn Fn(&mut Vec<u8>), expected: &str| {
        let mut file = good.clone();
        change(&mut file);
        let problem = refused(&repaired(file), what);
        assert!(problem.contains(expected), "{what}: {problem}");
    };
    let number = |value: i16| value.to_le_bytes();

    // Too few or too many numbers.
    check("the first number missing", &|file| drop(file.drain(LIST..LIST + 2)), "the list has");
    check("the last number missing", &|file| drop(file.drain(end - 2..end)), "the list has");
    check("no list at all", &|file| drop(file.drain(LIST..end)), "the list has 0");
    check("half a number missing", &|file| drop(file.drain(LIST..LIST + 1)), "the list has");
    check("half a number too much", &|file| file.insert(LIST, 0), "the list has");
    check("one number too many", &|file| drop(file.splice(LIST..LIST, number(200))), "the list has");
    check("one number twice", &|file| drop(file.splice(LIST..LIST, [file[LIST], file[LIST + 1]])), "the list has");
    // Too few or too many marks.
    let unmarked = (HEADER_BYTES..LIST).find(|place| good[*place] != 0x80).unwrap();
    let marked = (HEADER_BYTES..LIST).find(|place| good[*place] == 0x80).unwrap();
    check("a mark too many", &|file| file[unmarked] = 0x80, "the list has");
    check("a mark too few", &|file| file[marked] = 0, "the list has");

    // A number that has no business in the list. -128 has, because its byte is
    // the mark.
    for small in [-127, -1, 0, 1, 127] {
        let change = |file: &mut Vec<u8>| drop(file.splice(LIST..LIST + 2, number(small)));
        check("a small number in the list", &change, &format!("holds {small}, which belongs in one byte"));
    }
    for large in [-128, 128, -129, 700] {
        let mut file = good.clone();
        file.splice(LIST..LIST + 2, number(large));
        assert!(Network::from_bytes(&repaired(file)).is_ok(), "{large} belongs in the list");
    }
}

#[test]
fn a_small_file_for_another_kind_of_network_is_refused() {
    let good = good_file();
    for (field, name) in ["inputs", "hidden size", "activation", "QA", "QB", "SCALE"].into_iter().enumerate() {
        let mut file = good.clone();
        file[8 + 4 * field] ^= 2;
        let problem = refused(&repaired(file), name);
        assert!(problem.contains(&format!("network file has {name} = ")), "{problem}");
    }

    // Each form with the first bytes of the other one, and forms that do not
    // exist.
    let big = random_network(12, 127).to_bytes();
    for (file, first, expected) in [
        (&good, b"TALNET01", "must be exactly 197420 bytes"),
        (&big, b"TALNET02", "the list has"),
        (&good, b"TALNET00", "wrong first bytes"),
        (&good, b"TALNET03", "wrong first bytes"),
        (&good, b"talnet02", "wrong first bytes"),
    ] {
        let relabelled = repaired([first, &file[8..]].concat());
        let problem = refused(&relabelled, "a file with other first bytes");
        assert!(problem.contains(expected), "{problem}");
    }

    // Weights that could make a running total overflow (3.6), from the list.
    let mut net = Network::zeroed();
    for input in 64..96 {
        net.feature_weights[input][7] = 1_023;
    }
    net.feature_bias[7] = 31;
    small_file(&net);
    net.feature_bias[7] = 32;
    let problem = refused(&net.in_small_form().to_bytes(), "weights that are too large");
    assert!(problem.contains("too large"), "{problem}");
}

#[test]
fn nothing_in_a_file_is_ever_ignored() {
    // Change a byte anywhere and repair the checksum. The result is a file for
    // another network, or no network file at all. What must not happen is that
    // it is read as if nothing were wrong with it, so that two different files
    // give the same network.
    let mut rng = Rng(14);
    let small = good_file();
    let big = random_network(15, 300).to_bytes();
    for good in [small, big] {
        let network = Network::from_bytes(&good).unwrap();
        let (mut accepted, mut turned_down) = (0, 0);
        for round in 0..400 {
            let mut file = good.clone();
            // Every other time near the end, where the list is.
            let end = good.len() - 8;
            let place = if round % 2 == 0 { rng.below(end) } else { end - 1 - rng.below(1_000) };
            file[place] ^= 1 + rng.below(255) as u8;
            let file = repaired(file);
            match Network::from_bytes(&file) {
                Ok(other) => {
                    assert_ne!(other, network, "byte {place} makes no difference");
                    assert_eq!(other.to_bytes(), file, "byte {place} was changed on the way");
                    accepted += 1;
                }
                Err(_) => turned_down += 1,
            }
        }
        assert!(accepted > 100, "{accepted} accepted, {turned_down} refused");
    }
}
