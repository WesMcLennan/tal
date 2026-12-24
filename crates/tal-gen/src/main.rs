//! The `tal-gen` program. It reads the command line, starts the work, and
//! turns any problem into a clear message and a failure code. Everything else
//! is in the library next to it (`lib.rs`).

use std::process::exit;

use tal_data::console;
use tal_gen::args::{self, Request};
use tal_gen::run;

fn main() {
    match read_command_line() {
        Ok(Request::Help) => console::print(&args::help()),
        Ok(Request::Selfplay(settings)) => match run::selfplay(&settings) {
            Ok(summary) => console::print(&summary),
            Err(problem) => {
                console::remark(&format!("tal-gen: ERROR: {problem}"));
                exit(1);
            }
        },
        Err(problem) => {
            console::remark(&format!("tal-gen: {problem}.\nRun 'tal-gen --help' to see every setting."));
            exit(2);
        }
    }
}

fn read_command_line() -> Result<Request, String> {
    let mut words = Vec::new();
    for word in std::env::args_os().skip(1) {
        match word.into_string() {
            Ok(word) => words.push(word),
            Err(word) => return Err(format!("cannot read {word:?} on the command line (it is not valid text)")),
        }
    }
    args::read(&words)
}
