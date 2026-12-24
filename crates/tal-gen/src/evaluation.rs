//! Which evaluation Tal plays with: the hand-typed one, or a network.
//!
//! An "evaluation" is the part of the engine that puts a number on a position
//! without looking ahead. The search calls it thousands of times per move.
//!
//! # THE ONE PLACE TO CHANGE when the fast network evaluator arrives
//!
//! `docs/phase2-design.md`, sections 4.1 and 4.2, describes a fast network
//! evaluator (`NetEval`) and a type that can hold either kind (`AnyEval`).
//! They are being written separately, in `tal-core`. Until they are merged,
//! this file has stand-ins with the same names. The stand-in scores positions
//! with `Network::evaluate`, the reference version: slow, but correct.
//!
//! To swap in the fast one:
//!
//! 1. delete everything between the two "STAND-IN" lines below;
//! 2. import `AnyEval` and `NetEval` from `tal_core` instead;
//! 3. adjust the one line in `EvalChoice::evaluator` that builds a `NetEval`.
//!
//! No other file in this crate names an evaluator. Both versions must give
//! the same score for every position, so the swap must not change the data:
//! run `tal-gen` with `--net` and the same seed before and after, and the two
//! output files must be identical, byte for byte.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tal_core::eval::{Evaluator, PstEval};
use tal_core::nnue::Network;
use tal_core::position::Position;

/// The evaluation asked for on the command line. Loaded once, then shared by
/// every game.
pub enum EvalChoice {
    HandTyped,
    /// A network, and the file it came from. `Arc` lets several threads read
    /// the same network without copying it.
    Network { file: PathBuf, net: Arc<Network> },
}

impl EvalChoice {
    /// Reads the network file if one was given. A missing or damaged file is
    /// an error: falling back to the hand-typed evaluation would make data
    /// that is not what was asked for.
    pub fn load(net_file: Option<&Path>) -> Result<EvalChoice, String> {
        let Some(file) = net_file else { return Ok(EvalChoice::HandTyped) };
        let bytes = fs::read(file).map_err(|e| format!("cannot read the network {}: {e}", file.display()))?;
        let net = Network::from_bytes(&bytes)
            .map_err(|e| format!("cannot use the network {}: {e}", file.display()))?;
        Ok(EvalChoice::Network { file: file.to_path_buf(), net: Arc::new(net) })
    }

    /// A fresh evaluator. Every game gets its own.
    pub fn evaluator(&self) -> AnyEval {
        match self {
            EvalChoice::HandTyped => AnyEval::Pst(PstEval::new()),
            EvalChoice::Network { net, .. } => AnyEval::Net(Box::new(NetEval::new(Arc::clone(net)))),
        }
    }

    /// One line for the manifest that says exactly which evaluation was used.
    pub fn description(&self) -> String {
        match self {
            EvalChoice::HandTyped => format!("hand-typed ({})", PstEval::new().name()),
            EvalChoice::Network { file, net } => {
                format!("network {}, checksum {:016x}", file.display(), net.file_checksum())
            }
        }
    }
}

// ---------------- STAND-IN: delete from here when merging ----------------

/// Either kind of evaluation, chosen when the program runs.
pub enum AnyEval {
    Pst(PstEval),
    Net(Box<NetEval>),
}

impl Evaluator for AnyEval {
    fn evaluate(&mut self, pos: &Position) -> i32 {
        match self {
            AnyEval::Pst(eval) => eval.evaluate(pos),
            AnyEval::Net(eval) => eval.evaluate(pos),
        }
    }

    fn name(&self) -> &'static str {
        match self {
            AnyEval::Pst(eval) => eval.name(),
            AnyEval::Net(eval) => eval.name(),
        }
    }
}

/// Scores positions with the network's slow reference version.
pub struct NetEval {
    net: Arc<Network>,
}

impl NetEval {
    pub fn new(net: Arc<Network>) -> NetEval {
        NetEval { net }
    }
}

impl Evaluator for NetEval {
    fn evaluate(&mut self, pos: &Position) -> i32 {
        self.net.evaluate(pos)
    }

    fn name(&self) -> &'static str {
        "network (slow reference version)"
    }
}

// ---------------- STAND-IN: delete up to here when merging ---------------

#[cfg(test)]
mod tests {
    use super::*;
    use tal_core::nnue::feature_index;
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
        let choice =
            EvalChoice::Network { file: PathBuf::from("pawn.talnet"), net: Arc::new(pawn_network()) };
        let mut eval = choice.evaluator();
        assert_eq!(eval.evaluate(&pos("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1")), 400);
        // Black to move: White's pawn is not Black's own, so it counts 0.
        assert_eq!(eval.evaluate(&pos("4k3/8/8/8/8/8/4P3/4K3 b - - 0 1")), 0);
        // Black's own pawn on e7 is the mirror image of White's on e2.
        assert_eq!(eval.evaluate(&pos("4k3/4p3/8/8/8/8/8/4K3 b - - 0 1")), 400);
        assert!(choice.description().contains("pawn.talnet"));
    }

    #[test]
    fn without_a_file_the_hand_typed_evaluation_is_used() {
        let choice = EvalChoice::load(None).unwrap();
        let mut eval = choice.evaluator();
        for fen in ["4k3/8/8/8/8/8/8/3QK3 w - - 0 1", "4k3/8/8/8/8/8/8/3QK3 b - - 0 1"] {
            assert_eq!(eval.evaluate(&pos(fen)), PstEval::new().evaluate(&pos(fen)));
        }
        assert_eq!(choice.description(), "hand-typed (material + piece-square tables)");
    }

    #[test]
    fn a_missing_network_file_is_an_error() {
        let problem = EvalChoice::load(Some(Path::new("/no/such/file.talnet"))).err().unwrap();
        assert!(problem.contains("/no/such/file.talnet"), "{problem}");
    }
}
