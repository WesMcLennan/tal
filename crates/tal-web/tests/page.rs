//! Tests of the page itself, `web/play.html`.
//!
//! Most of the page is JavaScript, the language that browsers run, and so are its
//! tests. They are in `page.js`, which also explains how they work. This file only
//! hands them the page and starts them.
//!
//! That takes a program that can run JavaScript: Node, if it is installed, or else
//! the one that is part of every Mac. If there is neither, the test fails and says
//! so. A test that silently does nothing would be worse.

use std::path::Path;
use std::process::Command;

const RUNNERS: [&str; 2] =
    ["node", "/System/Library/Frameworks/JavaScriptCore.framework/Versions/Current/Helpers/jsc"];

fn read(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|problem| panic!("{}: {problem}", path.display()))
}

#[test]
fn the_page_does_what_it_should() {
    // `{:?}` puts a text in quotes, in a way that JavaScript understands as well.
    let program = format!("const PAGE = {:?};\n{}", read("../../web/play.html"), read("tests/page.js"));
    let file = std::env::temp_dir().join(format!("tal-page-{}.js", std::process::id()));
    std::fs::write(&file, program).unwrap();
    let run = RUNNERS.iter().find_map(|runner| Command::new(runner).arg(&file).output().ok());
    std::fs::remove_file(&file).unwrap();

    let run = run.expect("nothing here can run JavaScript, so the page was not tested: please install Node");
    let report = String::from_utf8_lossy(&run.stdout);
    let problems = String::from_utf8_lossy(&run.stderr);
    assert!(report.trim_end().ends_with("tests of the page passed"), "{report}{problems}");
}
