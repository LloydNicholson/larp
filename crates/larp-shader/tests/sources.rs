//! `larp_shader::SOURCES` (part of what identifies the translator, and so
//! of every kept translation's key) is the digest of every source of the
//! crate but the data entries of the rules by hash, each once (`build.rs`).
//!
//! Here, not in `src/`: a test in `src/` is left out of the digest, but
//! this one checks the digest's own count.

use std::path::{Path, PathBuf};

/// What a file of data entries begins with (`emit/by_hash/`, and
/// `emit/sites/table.rs`): each program's key takes its own entries, not
/// the translator's.
const DATA_ENTRIES: &str = "// The entries of ";

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Where `build.rs` leaves files out of the digest.
fn left_out(name: &str) -> bool {
    name.starts_with("emit/by_hash/") || name == "emit/sites/table.rs"
}

#[test]
fn sources_holds_every_source_but_the_data_entries_once() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let mut code = 0;
    for path in &files {
        let text = std::fs::read_to_string(path).unwrap();
        let name = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
        if text.starts_with(DATA_ENTRIES) {
            assert!(left_out(&name), "{name}: data entries outside `emit/by_hash/` and `emit/sites/table.rs`");
        } else {
            assert!(!left_out(&name), "{name}: code where `build.rs` leaves files out of the translator's digest");
            code += 1;
        }
    }
    assert_eq!(
        larp_shader::SOURCE_FILES.parse::<usize>().unwrap(),
        code,
        "`larp_shader::SOURCES` is not the digest of every source file once"
    );
}
