//! The manifest: a plain-text file that says how the data was made.
//!
//! A pile of positions is worthless if nobody knows where it came from. The
//! manifest holds every setting and the seed, so anyone can make the same
//! file again, and it counts everything that happened, so anything odd shows.
//!
//! It has one `name = value` on each line, easy to read for people and for
//! programs. Lines that start with `#` are remarks. There are no dates and no
//! speeds in it: those would differ between two runs of the same settings.

use std::fmt::Display;

use tal_core::nnue::checksum;
use tal_data::blocklist::BlockList;

use crate::args::Settings;
use crate::game::{DropReason, EndReason, MAX_HALF_MOVES, SCORE_LIMIT};
use crate::label::{LABEL_HASH_MB, LABEL_THREADS};
use crate::opening::{Refusal, OPENING_HALF_MOVES, OPENING_LIMIT};
use crate::player::search_switches;
use crate::program::Program;
use crate::totals::{count, CheckedTotals};

/// Everything the manifest talks about.
pub struct Manifest<'a> {
    pub program: Program,
    pub settings: &'a Settings,
    /// Which evaluation was used (see `EvalChoice::description`).
    pub evaluation: &'a str,
    /// Mixed games only: the evaluation that the network played against.
    pub opponent: Option<&'a str>,
    pub blocklist: &'a BlockList,
    /// The line in which the label engine gave its name, if one was used.
    pub label_name_line: Option<String>,
    pub totals: &'a CheckedTotals,
    pub data_bytes: u64,
    pub data_checksum: u64,
}

impl Manifest<'_> {
    pub fn text(&self) -> String {
        let settings = self.settings;
        let totals = self.totals.numbers();
        let mut page = Page::default();

        page.remark("How this file of training positions was made. Written by tal-gen.");
        page.remark("The positions are 32 bytes each (docs/phase2-design.md, section 5.1), in the");
        page.remark("order the games were played. They are not shuffled.");

        page.heading("Settings");
        page.line("program", concat!("tal-gen ", env!("CARGO_PKG_VERSION"), " selfplay"));
        page.remark("Many builds have the same version number. These two say which one it was.");
        page.line("program_commit", self.program.commit);
        page.line("program_checksum_fnv1a", format!("{:016x}", self.program.checksum));
        page.line("out", settings.out.display());
        page.line("games", settings.games);
        page.line("seed", settings.seed);
        page.line("nodes", settings.nodes);
        page.line("hash_mb", settings.hash_mb);
        page.line("evaluation", self.evaluation);
        if let Some(opponent) = self.opponent {
            page.remark("Mixed games: the network played only one side, White in the first game, Black");
            page.remark("in the second, White in the third and so on. This played the other side.");
            page.line("opponent", opponent);
        }
        page.line("search_switches", format!("{:?}", search_switches()));
        page.remark("The number of threads does not change the data.");
        page.line("threads", settings.threads);
        match &settings.blocklist {
            Some(file) => {
                page.remark("No position on this list was saved, and no mirror image of one either.");
                page.line("blocklist", file.display());
                page.line("blocklist_positions", self.blocklist.len());
                page.line("blocklist_checksum", format!("{:016x}", blocklist_checksum(self.blocklist)));
            }
            None => {
                page.remark("WARNING: positions from the test openings were NOT left out. A network");
                page.remark("trained on this data must not be tested on those openings.");
                page.line("blocklist", "none (--no-blocklist was given)");
            }
        }

        match &settings.label {
            Some(label) => {
                page.remark("The scores and depths in the data are this engine's, not Tal's.");
                page.line("label_engine", &label.program);
                page.line("label_engine_name_line", self.label_name_line.as_deref().unwrap_or("unknown"));
                page.line("label_depth", label.depth);
                page.line("label_threads", LABEL_THREADS);
                page.line("label_hash_mb", LABEL_HASH_MB);
                page.line("label_half_move_counter", "always 0 (the 50-move counter that the label engine was told)");
                page.line("label_timeout_seconds", label.timeout_seconds);
            }
            None => page.line("label_engine", "none (the scores are Tal's own)"),
        }

        page.heading("Fixed rules (docs/phase2-design.md, section 5.7)");
        page.line("opening_half_moves", OPENING_HALF_MOVES);
        page.line("opening_limit_centipawns", OPENING_LIMIT);
        page.line("max_half_moves", MAX_HALF_MOVES);
        page.line("score_limit_centipawns", SCORE_LIMIT);

        page.heading("Games");
        page.line("games_played", totals.games);
        page.line("white_wins", totals.white_wins);
        page.line("black_wins", totals.black_wins);
        page.line("draws", totals.draws);
        if self.opponent.is_some() {
            page.remark("The same results as the network's side saw them. They measure no strength:");
            page.remark("every move had the same number of positions and no clock, and the openings");
            page.remark("are random. Only a proper match (matches/README.md) measures strength.");
            page.line("network_wins", totals.network_wins);
            page.line("network_draws", totals.network_draws);
            page.line("network_losses", totals.network_losses);
        }
        for reason in EndReason::ALL {
            page.line(&format!("ended_{}", reason.name()), count(&totals.endings, reason));
        }
        page.remark("Lengths are in half-moves and include the random opening moves.");
        page.line("half_moves_total", totals.half_moves);
        page.line("half_moves_per_game", format!("{:.1}", totals.average_half_moves()));
        page.remark("Random openings thrown away and drawn again.");
        if self.opponent.is_some() {
            page.remark("Both evaluations judged every opening, and one refusal was enough.");
        }
        for reason in Refusal::ALL {
            page.line(&format!("openings_refused_{}", reason.name()), count(&totals.refused_openings, reason));
        }

        page.heading("Positions");
        page.remark("Considered: every position in which Tal chose a move. Each one was saved, or");
        page.remark("dropped and counted once, under the first of these rules that it broke.");
        page.line("positions_considered", totals.positions_considered());
        page.line("positions_saved", totals.saved);
        for reason in DropReason::ALL {
            page.line(&format!("dropped_{}", reason.name()), count(&totals.dropped, reason));
        }

        page.heading("The data file");
        page.remark("Positions of the same game are close relatives. To check a network on data it");
        page.remark("was not trained on, set aside whole files like this one, not single positions.");
        page.line("data_bytes", self.data_bytes);
        page.line("data_checksum_fnv1a", format!("{:016x}", self.data_checksum));
        page.text
    }
}

/// The checksum at the end of the block-list's file. It says exactly which
/// list was used, even if the file is later replaced.
fn blocklist_checksum(list: &BlockList) -> u64 {
    let bytes = list.to_bytes();
    checksum(&bytes[..bytes.len() - 8])
}

/// Text that grows line by line.
#[derive(Default)]
struct Page {
    text: String,
}

impl Page {
    fn line(&mut self, name: &str, value: impl Display) {
        self.text.push_str(&format!("{name} = {value}\n"));
    }

    fn remark(&mut self, text: &str) {
        self.text.push_str(&format!("# {text}\n"));
    }

    fn heading(&mut self, text: &str) {
        self.text.push_str(&format!("\n# ---- {text} ----\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::LabelSettings;
    use crate::totals::Totals;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    fn settings() -> Settings {
        Settings {
            out: PathBuf::from("data/a.bin"),
            games: 2,
            seed: 12345,
            blocklist: Some(PathBuf::from("data/blocklist.bin")),
            nodes: 700,
            threads: 3,
            hash_mb: 8,
            net: None,
            mixed: false,
            label: None,
        }
    }

    fn totals() -> CheckedTotals {
        let totals = Totals {
            games: 2,
            white_wins: 1,
            black_wins: 0,
            draws: 1,
            network_wins: 0,
            network_draws: 1,
            network_losses: 1,
            half_moves: 101,
            saved: 60,
            endings: BTreeMap::from([(EndReason::Checkmate, 1), (EndReason::Stalemate, 1)]),
            dropped: BTreeMap::from([(DropReason::InCheck, 20), (DropReason::MateScore, 5)]),
            refused_openings: BTreeMap::from([(Refusal::BeyondLimit, 3)]),
        };
        totals.check().unwrap()
    }

    const PROGRAM: Program = Program { commit: "c0ffee plus changes", checksum: 0xdef };

    fn values(settings: &Settings, totals: &CheckedTotals, blocklist: &BlockList) -> BTreeMap<String, String> {
        let manifest = Manifest {
            program: PROGRAM,
            settings,
            evaluation: "some evaluation",
            opponent: settings.mixed.then_some("another evaluation"),
            blocklist,
            label_name_line: settings.label.as_ref().map(|_| String::from("id name Teacher 3")),
            totals,
            data_bytes: 1920,
            data_checksum: 0xabc,
        };
        let mut found = BTreeMap::new();
        for line in manifest.text().lines().filter(|line| !line.is_empty() && !line.starts_with('#')) {
            let (name, value) = line.split_once(" = ").expect("every line is 'name = value'");
            assert!(found.insert(name.to_string(), value.to_string()).is_none(), "{name} appears twice");
        }
        found
    }

    #[test]
    fn every_setting_and_count_is_written_down() {
        let list = BlockList::from_keys(vec![1, 2, 3]);
        let found = values(&settings(), &totals(), &list);
        for (name, value) in [
            ("program_commit", "c0ffee plus changes"),
            ("program_checksum_fnv1a", "0000000000000def"),
            ("out", "data/a.bin"),
            ("games", "2"),
            ("seed", "12345"),
            ("nodes", "700"),
            ("threads", "3"),
            ("hash_mb", "8"),
            ("evaluation", "some evaluation"),
            ("blocklist", "data/blocklist.bin"),
            ("blocklist_positions", "3"),
            ("opening_half_moves", "8"),
            ("opening_limit_centipawns", "300"),
            ("max_half_moves", "400"),
            ("score_limit_centipawns", "2000"),
            ("games_played", "2"),
            ("white_wins", "1"),
            ("black_wins", "0"),
            ("draws", "1"),
            ("ended_checkmate", "1"),
            ("ended_stalemate", "1"),
            ("ended_repetition", "0"),
            ("ended_fifty_move_rule", "0"),
            ("ended_insufficient_material", "0"),
            ("ended_length_limit", "0"),
            ("half_moves_total", "101"),
            ("half_moves_per_game", "50.5"),
            ("openings_refused_beyond_limit", "3"),
            ("openings_refused_game_over", "0"),
            // 101 half-moves, 16 of them random.
            ("positions_considered", "85"),
            ("positions_saved", "60"),
            ("dropped_in_check", "20"),
            ("dropped_mate_score", "5"),
            ("dropped_blocklist", "0"),
            ("data_bytes", "1920"),
            ("data_checksum_fnv1a", "0000000000000abc"),
        ] {
            assert_eq!(found.get(name).map(String::as_str), Some(value), "{name}");
        }
        assert!(found["program"].starts_with("tal-gen ") && found["program"].ends_with(" selfplay"));
        // The v0.1.0 search: three techniques on, the newer ones off.
        let switches = &found["search_switches"];
        for on in ["quiescence", "hash_table", "move_ordering"] {
            assert!(switches.contains(&format!("{on}: true")), "{switches}");
        }
        for off in ["null_move", "late_move_reductions", "reverse_futility", "aspiration", "see"] {
            assert!(switches.contains(&format!("{off}: false")), "{switches}");
        }
    }

    #[test]
    fn mixed_games_are_written_down_and_only_they() {
        let list = BlockList::from_keys(vec![1]);
        let ordinary = values(&settings(), &totals(), &list);
        let mut mixed = values(&Settings { mixed: true, ..settings() }, &totals(), &list);
        for (name, value) in [
            ("opponent", "another evaluation"),
            ("network_wins", "0"),
            ("network_draws", "1"),
            ("network_losses", "1"),
        ] {
            assert_eq!(mixed.remove(name).as_deref(), Some(value), "{name}");
        }
        assert_eq!(mixed, ordinary);
    }

    #[test]
    fn the_label_engine_is_named() {
        let list = BlockList::from_keys(vec![1]);
        assert!(values(&settings(), &totals(), &list)["label_engine"].starts_with("none"));

        let label = LabelSettings { program: String::from("teacher"), depth: 9, timeout_seconds: 30 };
        let found = values(&Settings { label: Some(label), ..settings() }, &totals(), &list);
        for (name, value) in [
            ("label_engine", "teacher"),
            ("label_engine_name_line", "id name Teacher 3"),
            ("label_depth", "9"),
            ("label_threads", "1"),
            ("label_hash_mb", "16"),
            ("label_half_move_counter", "always 0 (the 50-move counter that the label engine was told)"),
            ("label_timeout_seconds", "30"),
        ] {
            assert_eq!(found[name], value, "{name}");
        }
    }

    #[test]
    fn the_block_list_is_identified_by_the_checksum_in_its_file() {
        let list = BlockList::from_keys(vec![1, 2, 3]);
        let file = list.to_bytes();
        let mut last_eight = [0u8; 8];
        last_eight.copy_from_slice(&file[file.len() - 8..]);
        let expected = format!("{:016x}", u64::from_le_bytes(last_eight));
        assert_eq!(values(&settings(), &totals(), &list)["blocklist_checksum"], expected);
    }

    #[test]
    fn running_without_a_block_list_is_written_down_loudly() {
        let without = Settings { blocklist: None, ..settings() };
        let found = values(&without, &totals(), &BlockList::empty());
        assert_eq!(found["blocklist"], "none (--no-blocklist was given)");
        let manifest = Manifest {
            program: PROGRAM,
            settings: &without,
            evaluation: "",
            opponent: None,
            blocklist: &BlockList::empty(),
            label_name_line: None,
            totals: &totals(),
            data_bytes: 0,
            data_checksum: 0,
        };
        assert!(manifest.text().contains("WARNING"));
    }
}
