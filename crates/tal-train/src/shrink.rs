//! Making a smaller file of a network, without changing the network.
//!
//! A network file can have two forms (design 3.5). `export` writes the big one,
//! with two bytes for each number. The small one has one byte for each number,
//! and in full only the few that do not fit into one. That is about half the
//! size. Tal plays exactly the same moves with either.
//!
//! "The same network" is a promise that has to be checked every time, because
//! nobody would notice a broken one by looking at the file. So the new file is
//! compared with the old one, number by number, once before it is written and
//! once more after it was read back from the disk.

use std::fs;
use std::path::Path;

use tal_core::nnue::{feature_index, Network, HIDDEN};
use tal_core::types::{Color, PieceType};

use crate::export::{is_marked_as_artificial, write_network_file};
use crate::log::grouped;

/// A network file, and the small one that was made from it.
#[derive(Debug)]
pub struct Shrunk {
    pub before: Network,
    /// As it was read back from the disk.
    pub after: Network,
    /// How many numbers were compared.
    pub compared: u64,
}

/// Reads the network file `from` and writes the same network in the small form
/// to `to`. Fails unless every number that a position can use is the same.
pub fn shrink(from: &Path, to: &Path) -> Result<Shrunk, String> {
    let file = fs::read(from).map_err(|e| format!("cannot read {}: {e}", from.display()))?;
    let before = Network::from_bytes(&file).map_err(|e| format!("{}: {e}", from.display()))?;
    let small = before.in_small_form();
    compare(&before, &small)?;
    let after = write_network_file(&small, is_marked_as_artificial(from), to)?;
    let compared = compare(&before, &after)?;
    Ok(Shrunk { before, after, compared })
}

/// Makes sure that every number that a position can use is the same in both
/// networks, and returns how many there are.
///
/// Which rows of weights those are does not come from the code that writes the
/// file. It would make the same mistake twice. Here it follows from the pieces:
/// every kind of piece on every square, but no pawns on the first and last rank.
/// (It is enough to look at the board from White's side. From Black's side, the
/// same rows belong to other pieces.)
fn compare(before: &Network, after: &Network) -> Result<u64, String> {
    let (mut compared, mut different) = (0, 0);
    let mut same = |a: i32, b: i32| {
        compared += 1;
        different += u64::from(a != b);
    };
    for color in [Color::White, Color::Black] {
        for kind in PieceType::ALL {
            let squares = if kind == PieceType::Pawn { 8..56 } else { 0..64 };
            for input in squares.map(|square| feature_index(Color::White, color, kind, square)) {
                for total in 0..HIDDEN {
                    let row = |network: &Network| i32::from(network.feature_weights[input][total]);
                    same(row(before), row(after));
                }
            }
        }
    }
    for total in 0..HIDDEN {
        same(i32::from(before.feature_bias[total]), i32::from(after.feature_bias[total]));
        for half in 0..2 {
            let weight = |network: &Network| i32::from(network.output_weights[half][total]);
            same(weight(before), weight(after));
        }
    }
    same(before.output_bias, after.output_bias);

    if different > 0 {
        return Err(format!(
            "{} of the {} numbers that a position can use are not the same in the small form. This is a bug. Do not \
             use the new file",
            grouped(different),
            grouped(compared)
        ));
    }
    Ok(compared)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempFolder;
    use tal_core::nnue::{FileForm, INPUTS};
    use tal_data::rng::Rng;
    use tal_data::sha256::sha256;

    /// Arbitrary numbers, most of them small. No two neighbours are the same.
    fn some_network() -> Network {
        let mut rng = Rng::new(5);
        let mut network = Network::zeroed();
        for row in network.feature_weights.iter_mut() {
            *row = std::array::from_fn(|i| 2 * rng.below(90) as i16 - 90 + (i % 2) as i16);
        }
        network.feature_weights[700][5] = 900;
        network.feature_bias = std::array::from_fn(|i| 3 * i as i16);
        network.output_weights = [std::array::from_fn(|i| i as i16), std::array::from_fn(|i| -(i as i16))];
        network.output_bias = 70_000;
        network
    }

    #[test]
    fn the_new_file_holds_the_same_network() {
        let folder = TempFolder::new("shrink");
        let network = some_network();
        let (big, small, again) = (folder.path("big.talnet"), folder.path("small.talnet"), folder.path("again.talnet"));
        fs::write(&big, network.to_bytes()).unwrap();
        let done = shrink(&big, &small).unwrap();
        // 736 x 128 + 128 + 2 x 128 + 1.
        assert_eq!(done.compared, 94_593);
        assert_eq!((&done.before, &done.after), (&network, &network.in_small_form()));
        assert_eq!(fs::read(&small).unwrap(), network.in_small_form().to_bytes());
        // Making a small file of a small file only copies it.
        assert_eq!(shrink(&small, &again).unwrap().before.file_form(), FileForm::Small);
        assert_eq!(fs::read(&small).unwrap(), fs::read(&again).unwrap());
    }

    #[test]
    fn a_change_to_any_number_in_use_is_noticed() {
        let network = some_network();
        let small = network.in_small_form();
        assert_eq!(compare(&network, &small), Ok(94_593));
        let noticed = |change: &dyn Fn(&mut Network)| {
            let mut other = small.clone();
            change(&mut other);
            compare(&network, &other).is_err_and(|e| e.contains("1 of the 94,593 numbers"))
        };
        let mut not_noticed = Vec::new();
        for input in 0..INPUTS {
            if !noticed(&|n| n.feature_weights[input][input % HIDDEN] += 1) {
                not_noticed.push(input);
            }
        }
        // White's and Black's pawns on the first and last rank. The rows for them
        // are different already, because the small form does not have them.
        let on_no_board: Vec<usize> = [0, 56, 384, 440].into_iter().flat_map(|first| first..first + 8).collect();
        assert_eq!(not_noticed, on_no_board);
        for total in 0..HIDDEN {
            assert!(noticed(&|n| n.feature_bias[total] -= 1));
            assert!(noticed(&|n| n.output_weights[0][total] += 1));
            assert!(noticed(&|n| n.output_weights[1][total] -= 1));
        }
        assert!(noticed(&|n| n.output_bias += 1));
    }

    /// The scripts that play the tests believe this list. From it they know which
    /// two files are the same network, so that no network is tested twice.
    #[test]
    fn the_list_in_nets_has_both_files_of_every_network() {
        let nets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nets");
        let list = fs::read_to_string(nets.join("README.md")).unwrap();
        // Looks for the row of this file, and returns the name of the network there.
        let listed_as = |network: &Network| {
            let bytes = network.to_bytes();
            let (size, checksum, sha256) = (grouped(bytes.len() as u64), network.file_checksum(), sha256(&bytes));
            let end = format!("| {size} | `{checksum:016x}` | {sha256} |");
            let row = list.lines().find(|row| row.contains(&end)).unwrap_or_else(|| panic!("no row with {end}"));
            let columns: Vec<&str> = row.split('|').map(str::trim).collect();
            assert!(columns[2].starts_with(if network.file_form() == FileForm::Big { "big" } else { "small" }), "{row}");
            columns[1].to_string()
        };
        let mut names = Vec::new();
        for file in fs::read_dir(nets).unwrap().map(|entry| entry.unwrap().path()) {
            if file.extension().is_some_and(|end| end == "talnet") {
                let network = Network::from_bytes(&fs::read(&file).unwrap()).unwrap();
                names.push(listed_as(&network));
                assert_eq!(names.last(), Some(&listed_as(&network.in_small_form())), "one network, two names");
            }
        }
        assert!(names.contains(&"`tal-r1-a1`".to_string()), "{names:?}");
    }

    #[test]
    fn nothing_is_written_if_something_is_wrong() {
        let folder = TempFolder::new("shrink-refused");
        let good = some_network().to_bytes();
        let mut damaged = good.clone();
        damaged[5_000] ^= 1;
        fs::write(folder.path("good.talnet"), &good).unwrap();
        fs::write(folder.path("damaged.talnet"), &damaged).unwrap();
        fs::write(folder.path("ARTIFICIAL-good.talnet"), &good).unwrap();
        for (from, to, message) in [
            ("missing.talnet", "new.talnet", "cannot read "),
            ("damaged.talnet", "new.talnet", "damaged.talnet: the network file is damaged"),
            ("good.talnet", "new.bin", "must end in .talnet"),
            ("good.talnet", "damaged.talnet", "already exists"),
            ("good.talnet", "good.talnet", "already exists"),
            ("ARTIFICIAL-good.talnet", "new.talnet", "its name must begin with ARTIFICIAL-"),
        ] {
            let error = shrink(&folder.path(from), &folder.path(to)).unwrap_err();
            assert!(error.contains(message), "{from} to {to}: {error}");
        }
        assert_eq!(fs::read_dir(folder.root()).unwrap().count(), 3, "a file was left behind");
        assert_eq!(fs::read(folder.path("good.talnet")).unwrap(), good);
        assert_eq!(fs::read(folder.path("damaged.talnet")).unwrap(), damaged);
        shrink(&folder.path("ARTIFICIAL-good.talnet"), &folder.path("ARTIFICIAL-new.talnet")).unwrap();
    }
}
