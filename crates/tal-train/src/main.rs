//! `tal-train`: trains Tal's neural network.
//!
//! The commands are described in `docs/phase2-design.md`, section 6. None is
//! built yet.

fn main() {
    eprintln!("tal-train: no commands are built yet. See docs/phase2-design.md.");
    eprintln!(
        "(training examples are {} bytes each, a network file is {} bytes)",
        tal_data::record::RECORD_BYTES,
        tal_core::nnue::FILE_BYTES
    );
    std::process::exit(2);
}
