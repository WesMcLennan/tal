//! A batch: one file of positions from games Tal played against itself.
//!
//! `tal-gen selfplay` makes them. It plays some thousand games and writes
//! their positions into one file, in the order they were played, with a
//! manifest next to it. A night of work is a row of such batches. `pool.rs`
//! turns them into one file for the trainer.
//!
//! Here each batch is checked: is it complete, and is it undamaged? Its
//! manifest looks different from those of this program. Every line is
//! `name = value`, and lines that start with `#` are remarks. No line says
//! VALID. tal-gen says that in another way: it writes the manifest only after
//! the last game, if all its counts add up, and only then does the data file
//! get its name. Until then the name ends in `.part`.
//!
//! So a batch is good if its manifest is whole and describes exactly this
//! file. The counts in the manifest are added up again, and the checksum in
//! it is compared with the file.
//!
//! All of that would also be right if tal-gen had a mistake in it and saved
//! nonsense. So the scores are looked at too: how deep the teacher searched,
//! how large they are, and whether the side that is clearly ahead usually won
//! the game (`Sense`).

use std::fs;
use std::path::{Path, PathBuf};

use tal_core::nnue::RunningChecksum;
use tal_core::types::PieceType;

use crate::manifest::{bare_name, beside, VALID};
use crate::record::{
    Record, RECORD_BYTES, RESULT_DRAW, RESULT_UNKNOWN, RESULT_WIN, SOURCE_STOCKFISH_LABELLED, SOURCE_TAL_SELFPLAY,
};
use crate::record_file::RecordFile;
use crate::sha256::{sha256, Sha256};

/// A batch whose manifest is in order. Whether the data fits it only shows
/// when it is read.
#[derive(Clone, Debug)]
pub struct Batch {
    pub path: PathBuf,
    /// The name of the file, without folders.
    pub name: String,
    pub claims: Claims,
    /// The SHA-256 of the manifest. It holds every setting of the games, so
    /// this pins them all down.
    pub manifest_sha256: String,
}

/// What tal-gen says about a batch, as far as it is needed here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claims {
    pub records: u64,
    /// FNV-1a of the whole data file.
    pub checksum: u64,
    /// The program and the seed of the games.
    pub made_by: String,
    /// The commit this program was built from. The first batches do not say it.
    pub commit: String,
    /// How Tal judged positions while it played: hand-typed or a network. Both,
    /// if they played against each other.
    pub evaluation: String,
    /// The checksum of the block-list the program had.
    pub blocklist: String,
    /// Who gave the positions their scores.
    pub teacher: String,
    /// How deep the teacher searched for each of them. `None` if it was Tal
    /// itself, because then the depth is another one for every position.
    pub depth: Option<u8>,
    /// Whether the teacher was always told that the 50-move counter is 0. The
    /// batches made before the evening of 24 December 2026 do not say so: there
    /// it knew the real one, and moved its scores towards 0 as the counter rose.
    pub counter_at_0: bool,
    /// Positions with a score further from 0 than this were not saved.
    pub score_limit: u64,
    /// The teacher as a number: the `source` of every record.
    pub source: u8,
}

impl Batch {
    /// Looks at a batch without reading its records: the name, the size and
    /// the manifest.
    pub fn open(path: &Path) -> Result<Batch, String> {
        let name = bare_name(path);
        if name.ends_with(".part") {
            return Err(format!(
                "{} is not finished. tal-gen gives a file a name without .part only when it is complete",
                path.display()
            ));
        }
        let records = RecordFile::open(path)?.total();
        let manifest = beside(path);
        let trouble = |problem: String| format!("{}: {problem}", manifest.display());
        let bytes = fs::read(&manifest).map_err(|e| {
            format!(
                "cannot read {}: {e}. Without its manifest, nothing shows whether {name} is complete",
                manifest.display()
            )
        })?;
        let text = std::str::from_utf8(&bytes).map_err(|_| trouble("this is not a text file".to_string()))?;
        let claims = Claims::from_text(text).map_err(trouble)?;
        if claims.records != records {
            return Err(trouble(format!(
                "it speaks of {} records, but {name} holds {records}. They do not belong together",
                claims.records
            )));
        }
        Ok(Batch { path: path.to_path_buf(), name, claims, manifest_sha256: sha256(&bytes) })
    }

    /// Reads the whole batch, hands every record to `visit`, and answers with
    /// the SHA-256 of the file. Fails if the data is not what the manifest
    /// describes. This is not known before the end, so nothing that `visit`
    /// has seen may be used after a failure.
    pub fn read(&self, mut visit: impl FnMut(&Record, &[u8; RECORD_BYTES])) -> Result<String, String> {
        let trouble = |problem: String| format!("{}: {problem}", self.path.display());
        let mut file = RecordFile::open(&self.path)?;
        let mut sha256 = Sha256::new();
        let mut checksum = RunningChecksum::new();
        let mut sense = Sense::default();
        while let Some(record) = file.next_record()? {
            check(&record, &self.claims)
                .map_err(|problem| trouble(format!("record {}: {problem}", file.total() - file.left())))?;
            // Exactly the 32 bytes the record was made from.
            let bytes = record.to_bytes();
            sha256.update(&bytes);
            checksum.add(&bytes);
            sense.look_at(&record);
            visit(&record, &bytes);
        }
        if checksum.value() != self.claims.checksum {
            return Err(trouble(format!(
                "this is not the data its manifest describes: the checksum is {:016x}, not {:016x}. Something \
                 damaged or changed it",
                checksum.value(),
                self.claims.checksum
            )));
        }
        sense.check().map_err(trouble)?;
        Ok(sha256.finish())
    }
}

/// Refuses records that tal-gen cannot have written for this batch.
fn check(record: &Record, claims: &Claims) -> Result<(), String> {
    let mut kings = [0; 2];
    record.for_each_piece(|color, kind, _| kings[color.idx()] += u32::from(kind == PieceType::King));
    if kings != [1, 1] {
        return Err(format!("White has {} kings and Black has {}", kings[0], kings[1]));
    }
    if record.source != claims.source {
        return Err(format!("its source is {}, but the manifest means source {}", record.source, claims.source));
    }
    if record.result == RESULT_UNKNOWN {
        return Err("the result of the game is missing".to_string());
    }
    if let Some(depth) = claims.depth.filter(|depth| *depth != record.depth) {
        return Err(format!("its depth is {}, but the manifest says depth {depth}", record.depth));
    }
    if u64::from(record.score.unsigned_abs()) > claims.score_limit {
        return Err(format!(
            "its score is {} centipawns, but the manifest says that no score is beyond {}",
            record.score, claims.score_limit
        ));
    }
    Ok(())
}

/// A side is clearly ahead if the teacher's score says so by at least this
/// many centipawns.
const CLEARLY_AHEAD: u16 = 300;

/// With fewer positions than this, a share of them says little.
const ENOUGH_TO_JUDGE: u64 = 1_000;

/// Of 100 positions with a side clearly ahead, in games that were not drawn,
/// this side must have won at least so many. In each of the first 35 batches it
/// won 92 or 93. With the wrong sign in front of every score it would be 8, and
/// with scores from White's point of view about 50.
const MUST_HAVE_WON: u64 = 70;

/// Compares the scores of a batch with how its games ended. This finds mistakes
/// that no checksum can find.
#[derive(Default)]
struct Sense {
    records: u64,
    /// Positions with a side clearly ahead, in games that were not drawn.
    clear: u64,
    /// In how many of them this side won the game.
    won: u64,
}

impl Sense {
    fn look_at(&mut self, record: &Record) {
        self.records += 1;
        if record.score.unsigned_abs() >= CLEARLY_AHEAD && record.result != RESULT_DRAW {
            self.clear += 1;
            // Score and result are both from the point of view of the side to
            // move.
            self.won += u64::from((record.score > 0) == (record.result == RESULT_WIN));
        }
    }

    fn check(&self) -> Result<(), String> {
        let Sense { records, clear, won } = self;
        // In the first 35 batches nearly every second position was clear.
        if *records >= 100 * ENOUGH_TO_JUDGE && *clear < ENOUGH_TO_JUDGE {
            return Err(format!(
                "in only {clear} of {records} positions the score is {CLEARLY_AHEAD} centipawns or more for a side, \
                 in a game that was not drawn. That is far too few, so something is wrong with the scores"
            ));
        }
        if *clear >= ENOUGH_TO_JUDGE && won * 100 < clear * MUST_HAVE_WON {
            return Err(format!(
                "the scores do not fit the games. In {clear} positions the score is {CLEARLY_AHEAD} centipawns or more \
                 for a side, in a game that was not drawn, but this side won only {won} of them. Perhaps the scores have \
                 the wrong sign or are not from the point of view of the side to move"
            ));
        }
        Ok(())
    }
}

/// The evaluation as tal-gen writes it, but without the folders of the
/// network's file. They could hold the name of a person.
fn without_folders(evaluation: &str) -> Result<String, String> {
    if evaluation.starts_with("hand-typed (") && !evaluation.contains('/') {
        return Ok(evaluation.to_string());
    }
    evaluation
        .strip_prefix("network ")
        .and_then(|rest| rest.rsplit_once(", checksum "))
        .map(|(file, checksum)| format!("network {}, checksum {checksum}", bare_name(Path::new(file))))
        .ok_or_else(|| format!("'evaluation = {evaluation}' is neither hand-typed nor a network"))
}

impl Claims {
    /// The teacher, and how deep it searched.
    pub fn scored_by(&self) -> String {
        match self.depth {
            Some(depth) => format!("{} at depth {depth}", self.teacher),
            None => self.teacher.clone(),
        }
    }

    /// Reads a manifest of tal-gen and adds up its counts.
    fn from_text(text: &str) -> Result<Claims, String> {
        let lines = Lines::from_text(text)?;
        let program = lines.get("program")?;
        let version = program.strip_prefix("tal-gen ").and_then(|rest| rest.strip_suffix(" selfplay"));
        if !version.is_some_and(|version| !version.is_empty() && !version.contains(' ')) {
            return Err(format!("the data was made by '{program}', not by 'tal-gen <version> selfplay'"));
        }
        // There is no such line today. But if there ever is one, or somebody
        // marked a bad batch with it, then it counts.
        if let Some(status) = lines.find("status").filter(|status| *status != VALID) {
            return Err(format!("the status is {status}, not {VALID}"));
        }
        lines.add_up()?;

        let checksum = lines.get("data_checksum_fnv1a")?;
        let checksum = Some(checksum)
            .filter(|text| text.len() == 16)
            .and_then(|text| u64::from_str_radix(text, 16).ok())
            .ok_or_else(|| format!("'data_checksum_fnv1a = {checksum}' is not a checksum"))?;
        let engine = lines.get("label_engine")?;
        let (teacher, depth, source) = if engine.starts_with("none (") {
            ("Tal itself".to_string(), None, SOURCE_TAL_SELFPLAY)
        } else {
            // The engine may have been started by its full path, and folder
            // names do not belong into the pool's manifest.
            let (engine, name_line) = (bare_name(Path::new(engine)), lines.get("label_engine_name_line")?);
            let depth = lines.number("label_depth")?;
            let depth = u8::try_from(depth).map_err(|_| format!("no record can hold 'label_depth = {depth}'"))?;
            (format!("{engine} ({name_line})"), Some(depth), SOURCE_STOCKFISH_LABELLED)
        };
        let counter_at_0 = match lines.find("label_half_move_counter") {
            None => false,
            Some(rule) if rule.starts_with("always 0 (") => true,
            Some(rule) => {
                return Err(format!("'label_half_move_counter = {rule}' is a rule this program does not know"))
            }
        };
        let mut evaluation = without_folders(lines.get("evaluation")?)?;
        if let Some(opponent) = lines.find("opponent") {
            evaluation = format!("{evaluation} against {}", without_folders(opponent)?);
        }
        Ok(Claims {
            records: lines.number("positions_saved")?,
            checksum,
            made_by: format!("{program}, seed {}", lines.number("seed")?),
            commit: lines.find("program_commit").unwrap_or("not recorded").to_string(),
            evaluation,
            blocklist: lines.find("blocklist_checksum").unwrap_or("none").to_string(),
            teacher,
            depth,
            counter_at_0,
            score_limit: lines.number("score_limit_centipawns")?,
            source,
        })
    }
}

/// The lines of a manifest of tal-gen, without the remarks.
struct Lines<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Lines<'a> {
    fn from_text(text: &'a str) -> Result<Lines<'a>, String> {
        let mut lines: Lines = Lines(Vec::new());
        // In a name with a blank too many, for example, nobody would find a
        // status that says INVALID.
        let is_name = |text: &str| text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        for line in text.lines().filter(|line| !line.is_empty() && !line.starts_with('#')) {
            let (name, value) = line
                .split_once(" = ")
                .filter(|(name, _)| is_name(name))
                .ok_or_else(|| format!("the line '{line}' is not 'name = value', so tal-gen did not write this"))?;
            if lines.find(name).is_some() {
                return Err(format!("there are two lines called '{name}'"));
            }
            lines.0.push((name, value));
        }
        Ok(lines)
    }

    fn find(&self, name: &str) -> Option<&'a str> {
        self.0.iter().find(|(other, _)| *other == name).map(|(_, value)| *value)
    }

    fn get(&self, name: &str) -> Result<&'a str, String> {
        self.find(name).ok_or_else(|| format!("there is no line '{name}'"))
    }

    fn number(&self, name: &str) -> Result<u64, String> {
        let value = self.get(name)?;
        value.parse().map_err(|_| format!("'{name} = {value}' is not a whole number"))
    }

    /// The sum of all counts whose names begin with `start`.
    fn sum(&self, start: &str) -> Result<u128, String> {
        let names = self.0.iter().map(|(name, _)| *name).filter(|name| name.starts_with(start));
        names.map(|name| self.number(name).map(u128::from)).sum()
    }

    /// tal-gen writes a manifest only if its counts add up. If they do not,
    /// this is not what it wrote.
    fn add_up(&self) -> Result<(), String> {
        // With 128 bits, no number in the file can be too large to calculate
        // with.
        let count = |name| self.number(name).map(u128::from);
        let games = count("games_played")?;
        let considered = count("positions_considered")?;
        let saved = count("positions_saved")?;
        if games == 0 || saved == 0 {
            return Err("the batch is empty".to_string());
        }
        // These lines are only there if a network played against an opponent.
        let by_the_network = match self.find("opponent") {
            Some(_) => count("network_wins")? + count("network_draws")? + count("network_losses")?,
            None => games,
        };
        for (what, found, expected) in [
            ("the games played are not the games asked for", games, count("games")?),
            (
                "the wins, losses and draws are not all games",
                count("white_wins")? + count("black_wins")? + count("draws")?,
                games,
            ),
            ("the wins, losses and draws of the network's side are not all games", by_the_network, games),
            ("the reasons why games ended do not cover all games", self.sum("ended_")?, games),
            (
                "the random opening moves and the positions considered are not all half-moves",
                games * count("opening_half_moves")? + considered,
                count("half_moves_total")?,
            ),
            (
                "the positions saved and dropped are not all positions considered",
                saved + self.sum("dropped_")?,
                considered,
            ),
            ("the size does not fit the positions saved", count("data_bytes")?, saved * RECORD_BYTES as u128),
        ] {
            if found != expected {
                return Err(format!("the numbers do not add up: {what} ({found}, not {expected})"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::RESULT_LOSS;

    /// The lines of a manifest that are looked at, with numbers that add up.
    const GOOD: &str = "\
# a remark

program = tal-gen 0.2.0-dev selfplay
games = 3
seed = 1001
evaluation = hand-typed (material + piece-square tables)
search_switches = Features { quiescence: true, see: false }
label_engine = /home/ann/bin/stockfish
label_engine_name_line = id name Stockfish 19
label_depth = 8
opening_half_moves = 8
score_limit_centipawns = 2000
games_played = 3
white_wins = 1
black_wins = 0
draws = 2
ended_checkmate = 1
ended_repetition = 2
half_moves_total = 324
positions_considered = 300
positions_saved = 240
dropped_in_check = 20
dropped_capture_or_promotion = 40
data_bytes = 7680
data_checksum_fnv1a = 00000000000000ab
";

    #[test]
    fn a_good_manifest_is_understood() {
        let claims = Claims::from_text(GOOD).unwrap();
        let expected = Claims {
            records: 240,
            checksum: 0xab,
            made_by: "tal-gen 0.2.0-dev selfplay, seed 1001".to_string(),
            commit: "not recorded".to_string(),
            evaluation: "hand-typed (material + piece-square tables)".to_string(),
            blocklist: "none".to_string(),
            teacher: "stockfish (id name Stockfish 19)".to_string(),
            depth: Some(8),
            counter_at_0: false,
            score_limit: 2000,
            source: SOURCE_STOCKFISH_LABELLED,
        };
        assert_eq!(claims, expected);
        assert_eq!(claims.scored_by(), "stockfish (id name Stockfish 19) at depth 8");

        // With a network, a block-list and the commit of a newer tal-gen.
        let more = GOOD.replace("hand-typed (material + piece-square tables)", "network /home/ann/a net.talnet, checksum ab")
            + "program_commit = c0ffee plus changes\nblocklist_checksum = 6e2a463b2220b146\n";
        let claims = Claims::from_text(&more).unwrap();
        assert_eq!(claims.evaluation, "network a net.talnet, checksum ab");
        assert_eq!((claims.commit.as_str(), claims.blocklist.as_str()), ("c0ffee plus changes", "6e2a463b2220b146"));

        // Games between a network and the hand-typed evaluation, scored by the
        // rule of 24 December 2026.
        let hand_typed = "hand-typed (material + piece-square tables)";
        let mixed = format!(
            "{more}opponent = {hand_typed}\nnetwork_wins = 0\nnetwork_draws = 2\nnetwork_losses = 1\n\
             label_half_move_counter = always 0 (the 50-move counter)\n"
        );
        let claims_of_mixed = Claims::from_text(&mixed).unwrap();
        assert_eq!(claims_of_mixed.evaluation, format!("network a net.talnet, checksum ab against {hand_typed}"));
        assert!(claims_of_mixed.counter_at_0 && !claims.counter_at_0);
        let one_too_many = mixed.replace("network_wins = 0", "network_wins = 1");
        assert!(Claims::from_text(&one_too_many).unwrap_err().contains("of the network's side"));

        // Without a label engine, those lines are missing.
        let own = GOOD.replace("/home/ann/bin/stockfish", "none (the scores are Tal's own)");
        let own: String = own.split_inclusive('\n').filter(|line| !line.starts_with("label_engine_")).collect();
        let claims = Claims::from_text(&own).unwrap();
        assert_eq!((claims.scored_by().as_str(), claims.source), ("Tal itself", SOURCE_TAL_SELFPLAY));
        assert_eq!(claims.depth, None);

        // A status would do no harm if it is the right one.
        assert!(Claims::from_text(&format!("{GOOD}status = VALID\n")).is_ok());
    }

    #[test]
    fn a_manifest_with_anything_wrong_is_refused() {
        for (old, new, clue) in [
            ("tal-gen 0.2.0-dev selfplay", "tal-gen 0.2.0-dev", "made by 'tal-gen 0.2.0-dev'"),
            ("tal-gen 0.2.0-dev selfplay", "tal-gen selfplay", "made by"),
            ("tal-gen 0.2.0-dev selfplay", "tal-gen  selfplay", "made by"),
            ("tal-gen 0.2.0-dev selfplay", "tal-gen 0.2.0-dev or not selfplay", "made by"),
            ("tal-gen 0.2.0-dev selfplay", "tal-data 0.2.0-dev", "made by"),
            ("# a remark", "status = INCOMPLETE", "the status is INCOMPLETE, not VALID"),
            ("# a remark", "status = valid", "the status is valid, not VALID"),
            ("# a remark", "[pool]", "the line '[pool]' is not 'name = value'"),
            ("# a remark", "status: INVALID", "the line 'status: INVALID' is not"),
            ("# a remark", "status  = INVALID", "the line 'status  = INVALID' is not"),
            ("# a remark", " status = INVALID", "the line ' status = INVALID' is not"),
            ("# a remark", "Status = INVALID", "the line 'Status = INVALID' is not"),
            ("# a remark", "seed = 1001", "two lines called 'seed'"),
            ("seed = 1001", "seed = ", "'seed = ' is not a whole number"),
            ("games = 3", "games = 4", "(3, not 4)"),
            ("draws = 2", "draws = 1", "wins, losses and draws"),
            ("ended_repetition = 2", "ended_repetition = 3", "why games ended"),
            ("half_moves_total = 324", "half_moves_total = 325", "all half-moves"),
            ("dropped_in_check = 20", "dropped_in_check = 21", "saved and dropped"),
            ("dropped_in_check = 20", "dropped_in_check = many", "not a whole number"),
            ("data_bytes = 7680", "data_bytes = 7648", "the size does not fit"),
            // Sums that do not fit into 64 bits.
            ("dropped_in_check = 20", "dropped_in_check = 18446744073709551615", "saved and dropped"),
            ("opening_half_moves = 8", "opening_half_moves = 18446744073709551615", "all half-moves"),
            ("00000000000000ab", "ab", "is not a checksum"),
            ("00000000000000ab", "00000000000000ag", "is not a checksum"),
            ("label_depth = 8", "label_depth = 256", "no record can hold"),
            ("evaluation = hand-typed (", "evaluation = guesses (", "neither hand-typed nor a network"),
            ("evaluation = hand-typed (", "evaluation = hand-typed (/home/ann/", "neither hand-typed nor a network"),
            ("# a remark", "opponent = hand-typed (tables)", "there is no line 'network_wins'"),
            (
                "# a remark",
                "opponent = somebody\nnetwork_wins = 3\nnetwork_draws = 0\nnetwork_losses = 0",
                "neither hand-typed nor a network",
            ),
            ("# a remark", "label_half_move_counter = always 0", "a rule this program does not know"),
            ("# a remark", "label_half_move_counter = 7", "a rule this program does not know"),
        ] {
            assert!(GOOD.contains(old), "{old}");
            let problem = Claims::from_text(&GOOD.replace(old, new)).unwrap_err();
            assert!(problem.contains(clue), "'{old}' -> '{new}' should say '{clue}', not: {problem}");
        }
        // Every line but the remark and the search switches has to be there.
        // A reason that is missing shows because the others do not add up.
        for line in GOOD.lines().skip(2).filter(|line| !line.starts_with("search_switches")) {
            let without = GOOD.replacen(&format!("{line}\n"), "", 1);
            assert!(Claims::from_text(&without).is_err(), "nobody missed '{line}'");
        }
        assert!(Claims::from_text("").unwrap_err().contains("no line 'program'"));
    }

    /// What becomes of a batch with these positions: how many, with which score,
    /// and how the game ended for the side to move.
    fn judge(positions: &[(u64, i16, u8)]) -> Result<(), String> {
        let position = tal_core::position::Position::startpos();
        let mut sense = Sense::default();
        for &(count, score, result) in positions {
            let any = Record::from_position(&position, 0, result, 8, SOURCE_STOCKFISH_LABELLED).unwrap();
            (0..count).for_each(|_| sense.look_at(&Record { score, ..any }));
        }
        sense.check()
    }

    #[test]
    fn scores_have_to_fit_the_games() {
        // 70 of 100 are enough, whichever side is to move.
        assert_eq!(judge(&[(400, 300, RESULT_WIN), (300, -300, RESULT_LOSS), (300, 900, RESULT_LOSS)]), Ok(()));
        for wrong in [
            [(400, 300, RESULT_WIN), (299, -300, RESULT_LOSS), (301, 900, RESULT_LOSS)],
            [(400, 300, RESULT_WIN), (299, -300, RESULT_LOSS), (301, i16::MIN, RESULT_WIN)],
            // Small leads and draws say nothing for or against the scores.
            [(699, 300, RESULT_WIN), (301, 300, RESULT_LOSS), (9_000, 299, RESULT_WIN)],
            [(699, 300, RESULT_WIN), (301, 300, RESULT_LOSS), (9_000, 2_000, RESULT_DRAW)],
        ] {
            let problem = judge(&wrong).unwrap_err();
            assert!(problem.contains("In 1000 positions") && problem.contains("won only 699 of them"), "{problem}");
        }
        // Too few to say anything.
        assert_eq!(judge(&[(999, 300, RESULT_LOSS)]), Ok(()));
        // But in a batch of the usual size there have to be more.
        assert_eq!(judge(&[(1_000, 300, RESULT_WIN), (99_000, 0, RESULT_WIN)]), Ok(()));
        let problem = judge(&[(999, 300, RESULT_WIN), (99_001, 0, RESULT_WIN)]).unwrap_err();
        assert!(problem.contains("in only 999 of 100000 positions"), "{problem}");
    }

    #[test]
    fn an_empty_batch_is_refused() {
        let empty = GOOD
            .replace("positions_saved = 240", "positions_saved = 0")
            .replace("dropped_in_check = 20", "dropped_in_check = 260")
            .replace("data_bytes = 7680", "data_bytes = 0");
        assert!(Claims::from_text(&empty).unwrap_err().contains("empty"));
    }
}
