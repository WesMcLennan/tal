//! Which evaluation Tal plays with: the hand-typed one, or a network.
//!
//! An "evaluation" is the part of the engine that puts a number on a position
//! without looking ahead. The search calls it thousands of times per move.
//!
//! Both kinds are the engine's own code, the same that plays Tal's matches:
//! `PstEval` and `NetEval`, and `AnyEval`, which holds whichever is in use. A
//! network is worked out by `NetEval`, the fast version, which must give the
//! same score for every position as `Network::evaluate`, the slow and simple
//! one. A test in `tests/program/selfplay.rs` makes games with a network and
//! checks them against the slow one.

use std::fs;
use std::path::Path;

use tal_core::eval::{AnyEval, Evaluator, PstEval};
use tal_core::net_eval::NetEval;
use tal_core::nnue::Network;

/// The evaluation asked for on the command line. Loaded once for all games.
pub struct EvalChoice {
    /// Never used for scoring. Every game gets a fresh copy of it.
    original: AnyEval,
    description: String,
    network_checksum: Option<u64>,
}

impl EvalChoice {
    /// Reads the network file if one was given. A missing or damaged file is
    /// an error: falling back to the hand-typed evaluation would make data
    /// that is not what was asked for.
    pub fn load(net_file: Option<&Path>) -> Result<EvalChoice, String> {
        let Some(file) = net_file else {
            let eval = PstEval::new();
            let description = format!("hand-typed ({})", eval.name());
            return Ok(EvalChoice { original: AnyEval::Pst(eval), description, network_checksum: None });
        };
        let unusable = |problem| format!("cannot use the network {}: {problem}", file.display());
        let bytes = fs::read(file).map_err(|e| format!("cannot read the network {}: {e}", file.display()))?;
        let net = Network::from_bytes(&bytes).map_err(unusable)?;
        let checksum = net.file_checksum();
        let description = format!("network {}, checksum {checksum:016x}", file.display());
        let eval = NetEval::new(net).map_err(unusable)?;
        Ok(EvalChoice { original: AnyEval::Net(Box::new(eval)), description, network_checksum: Some(checksum) })
    }

    /// An evaluator that remembers nothing. Every game gets its own.
    pub fn evaluator(&self) -> AnyEval {
        self.original.fresh()
    }

    /// One line for the manifest that says exactly which evaluation was used.
    pub fn description(&self) -> &str {
        &self.description
    }

    /// The checksum of the network's file, which tells it apart from every
    /// other network. `None` for the hand-typed evaluation.
    pub fn network_checksum(&self) -> Option<u64> {
        self.network_checksum
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::tests::Folder;
    use tal_core::nnue::feature_index;
    use tal_core::position::Position;
    use tal_core::types::{Color, PieceType};

    /// The network worked out by hand in `tal_core::nnue`: the side to move's
    /// own pawn on e2 (seen from its own side of the board) is worth exactly
    /// 400 centipawns, and nothing else is worth anything.
    fn pawn_network() -> Network {
        let mut net = Network::zeroed();
        net.feature_weights[feature_index(Color::White, Color::White, PieceType::Pawn, 12)][0] = 255;
        net.output_weights[0][0] = 64;
        net
    }

    fn pos(fen: &str) -> Position {
        Position::from_fen(fen).unwrap()
    }

    #[test]
    fn a_network_evaluator_gives_the_networks_scores() {
        let folder = Folder::new("network");
        let file = folder.paths().data;
        // A network file can have two forms, and either will do.
        for net in [pawn_network(), pawn_network().in_small_form()] {
            fs::write(&file, net.to_bytes()).unwrap();
            let choice = EvalChoice::load(Some(&file)).unwrap();
            let mut eval = choice.evaluator();
            assert_eq!(eval.evaluate(&pos("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1")), 400);
            // Black to move: White's pawn is not Black's own, so it counts 0.
            assert_eq!(eval.evaluate(&pos("4k3/8/8/8/8/8/4P3/4K3 b - - 0 1")), 0);
            // Black's own pawn on e7 is the mirror image of White's on e2.
            assert_eq!(eval.evaluate(&pos("4k3/4p3/8/8/8/8/8/4K3 b - - 0 1")), 400);
            assert!(choice.description().contains(&file.display().to_string()));
            assert_eq!(choice.network_checksum(), Some(net.file_checksum()));
        }
    }

    #[test]
    fn without_a_file_the_hand_typed_evaluation_is_used() {
        let choice = EvalChoice::load(None).unwrap();
        let mut eval = choice.evaluator();
        for fen in ["4k3/8/8/8/8/8/8/3QK3 w - - 0 1", "4k3/8/8/8/8/8/8/3QK3 b - - 0 1"] {
            assert_eq!(eval.evaluate(&pos(fen)), PstEval::new().evaluate(&pos(fen)));
        }
        assert_eq!(choice.description(), "hand-typed (material + piece-square tables)");
        assert_eq!(choice.network_checksum(), None);
    }

    #[test]
    fn a_missing_network_file_is_an_error() {
        let problem = EvalChoice::load(Some(Path::new("/no/such/file.talnet"))).err().unwrap();
        assert!(problem.contains("/no/such/file.talnet"), "{problem}");
    }
}
