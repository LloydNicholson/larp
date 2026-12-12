//! `LARP_SHADER_SOURCES`: the digest of the translator's sources as the
//! shader cache keys on them (`src_hash.rs`, `larp_shader::SOURCES`):
//! every `.rs` file under `src`, without comments, doc comments and
//! `#[cfg(test)]` items, but the data files of the rules by hash
//! (`emit/by_hash/*.rs` and `emit/sites/table.rs`) and the scoped
//! subsystems, which each program's key takes what applies to it of
//! (`emit::rules_for`, `larp_shader::scoped_sources`), and the files
//! outside translation (`larp_shader::aux_sources`). The files left are
//! `larp_shader::sources` (`tests/sources.rs`). With no
//! `rerun-if-changed` line this runs again whenever a file of the package
//! changes.

#[path = "src_hash.rs"]
mod src_hash;

use std::path::{Path, PathBuf};

/// Kept per program by `emit::rules_for` (`larp_shader::scoped_sources`).
const SCOPED: &[&str] = &[
    "src/emit/alike.rs",
    "src/emit/bitcode/pairs.rs",
    "src/emit/counted.rs",
    "src/emit/intersect.rs",
    "src/emit/lower/perm.rs",
    "src/emit/own_bits.rs",
    "src/emit/rayquery.rs",
    "src/emit/sites/plan.rs",
];

/// Outside translation (`larp_shader::aux_sources`).
const AUX: &[&str] = &[
    "src/emit/buffer_tests.rs",
    "src/emit/host.rs",
    "src/emit/partial_wave_tests.rs",
    "src/emit/rect.rs",
    "src/emit/tail_tests.rs",
    "src/emit/validator.rs",
    "src/ir/tests.rs",
];

/// The sources under `dir` (relative to `root`), sorted, but the rules'
/// data files and the scoped and auxiliary files.
fn sources(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(root.join(dir))
        .expect("larp-shader sources")
        .map(|e| e.expect("larp-shader source entry").path())
        .collect();
    entries.sort();
    for path in entries {
        let rel = path.strip_prefix(root).expect("under the root").to_path_buf();
        let name = rel.to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            if name != "src/emit/by_hash" {
                sources(root, &rel, out);
            }
        } else if name.ends_with(".rs")
            && name != "src/emit/sites/table.rs"
            && !SCOPED.contains(&name.as_str())
            && !AUX.contains(&name.as_str())
        {
            out.push(rel);
        }
    }
}

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    sources(&root, Path::new("src"), &mut files);
    let digest = src_hash::digest(&root, &files).expect("larp-shader sources read");
    println!("cargo:rustc-env=LARP_SHADER_SOURCES={digest}");
    println!("cargo:rustc-env=LARP_SHADER_SOURCE_FILES={}", files.len());
    let list: Vec<String> = files.iter().map(|f| f.to_string_lossy().replace('\\', "/")).collect();
    println!("cargo:rustc-env=LARP_SHADER_SOURCE_LIST={}", list.join(";"));
}
