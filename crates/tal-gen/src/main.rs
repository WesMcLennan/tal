//! `tal-gen`: makes training positions by having Tal play itself.
//!
//! The commands are described in `docs/phase2-design.md`, section 5.7. None
//! is built yet.

fn main() {
    eprintln!("tal-gen: no commands are built yet. See docs/phase2-design.md.");
    eprintln!(
        "(training examples are {} bytes each, a network has {} inputs)",
        tal_data::record::RECORD_BYTES,
        tal_core::nnue::INPUTS
    );
    std::process::exit(2);
}
