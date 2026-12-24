//! How new is the validation set?
//!
//! The last records of a pool are set aside as the validation set (design,
//! section 5.6). The trainer never trains on them. It only checks on them
//! how well the network does with positions it was not trained on. That
//! check is worth something only if the positions really are new to the
//! network, and some are not.
//!
//! The Lichess file has one line for each position, but it counts more things
//! as different than we do. The same board with other castling rights, or
//! with a pawn that could be taken en passant, has a line of its own there
//! and a score of its own. In our records the two look the same, because the
//! network gets to see neither (`record.rs`). And to the network a position
//! and its mirror image are the same too (`mirror.rs`). So a pool holds some
//! positions more than once, and it is left to chance on which side of the
//! border each copy ends up.
//!
//! Nothing is thrown away because of this. But whoever reads the trainer's
//! numbers should know how large the effect is, so `shuffle` counts these
//! positions and writes the number into the pool's manifest. It looks at
//! everything before the border. If the trainer uses only a part of that,
//! the true number is smaller.

use std::path::Path;

use crate::mirror::seen_by_the_network;
use crate::record_file::RecordFile;

/// Counts how many of the last `last` records of a file show the network a
/// position that also occurs somewhere before them.
///
/// Reads the whole file once, and needs 9 bytes of memory for each of the
/// last records, but none for the others.
pub fn seen_before(path: &Path, last: u64) -> Result<u64, String> {
    let mut file = RecordFile::open(path)?;
    let border = file
        .total()
        .checked_sub(last)
        .ok_or_else(|| format!("{} holds only {} records, not {last}", path.display(), file.total()))?;

    // The keys of the last records, sorted, so that one can be found fast.
    file.go_to(border)?;
    let mut keys = Vec::with_capacity(last as usize);
    while let Some(record) = file.next_record()? {
        keys.push(seen_by_the_network(&record));
    }
    keys.sort_unstable();

    // Equal keys now stand side by side. What is found out about them is
    // noted at the first one.
    let first_place = |key: u64| keys.partition_point(|&other| other < key);
    let mut found = vec![false; keys.len()];
    file.go_to(0)?;
    while file.left() > last {
        let Some(record) = file.next_record()? else { break };
        let key = seen_by_the_network(&record);
        let place = first_place(key);
        if keys.get(place) == Some(&key) {
            found[place] = true;
        }
    }
    Ok(keys.iter().filter(|&&key| found[first_place(key)]).count() as u64)
}
