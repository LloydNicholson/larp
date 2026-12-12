//! Xbox Series shaders to host shaders.
//!
//! An Xbox Series shader is a standard DXBC container ([`dxbc`]). Its `DXIL`
//! part ([`dxil`]) may carry Xbox additions around the LLVM bitcode: an
//! `XDAT` table before it indexing blobs after it, among them `xbop`
//! (compiler options) and the zlib-compressed GFX10 code. The bitcode may use
//! console-only intrinsics, so the GFX10 code is translated in general.

/// `eprintln!` for this crate without the standard one's panic when the
/// write fails (a closed pipe, a full disk): this crate runs in the
/// title's process, where that panic ends the game. As `larp_core::out`,
/// which this crate does not depend on. Defined before the modules.
/// (Tests keep the standard one, whose lines the test harness captures.)
#[cfg(not(test))]
#[allow(unused_macros)]
macro_rules! eprintln {
    ($($line:tt)*) => {{
        use ::std::io::Write as _;
        let _ = ::std::writeln!(::std::io::stderr().lock(), $($line)*);
    }};
}

pub mod bvh;
pub mod dxbc;
pub mod dxil;
pub mod emit;
pub mod gfx10;
pub mod io;
pub mod ir;
pub mod native;
pub mod resource;
pub mod spill;
pub mod structure;

pub use dxbc::{Container, FourCC, Part};
pub use dxil::{DxilProgram, ShaderKind, XboxExtras};
pub use native::{
    HwStage, NativeProgram, ResourceType, RootParam, RootType, UsedResource, native_programs,
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ShaderError {
    #[error("not a DXBC container")]
    NotDxbc,
    #[error("malformed shader: {0}")]
    Malformed(&'static str),
    #[error("GFX10 code at {offset:#x}: {reason}")]
    Isa { offset: usize, reason: &'static str },
    /// Valid code the translator cannot handle yet: an opcode name or a construct.
    #[error("GFX10 code at {offset:#x}: {what} is not supported")]
    Unsupported { offset: usize, what: &'static str },
}

/// The translator's own sources, by which translations kept on disk tell
/// whether this translator made them (`larp-gpu` `shader_cache`): the
/// BLAKE3 (hex) of the files of [`sources`] (every source file of the crate
/// but the data files of the rules by hash, the scoped subsystems that
/// [`emit::rules_for`] keys per program, and the files outside translation,
/// [`scoped_sources`], [`aux_sources`]), each as its tokens without
/// comments, doc comments and `#[cfg(test)]` items (`build.rs`,
/// `src_hash.rs`). A rebuild that
/// changed no token of the code keeps them (the fork larp-amd, 4436f8f1);
/// a change to comments, documentation or tests alone does too.
pub const SOURCES: &str = env!("LARP_SHADER_SOURCES");

/// How many files [`SOURCES`] is the digest of.
pub const SOURCE_FILES: &str = env!("LARP_SHADER_SOURCE_FILES");

/// The files [`SOURCES`] is the digest of, relative to the crate, `;`
/// between them (`tests/sources.rs` checks they are [`sources`]).
pub const SOURCE_LIST: &str = env!("LARP_SHADER_SOURCE_LIST");

/// Subsystem sources included per-program via [`emit::rules_for`] rather than
/// hashing them into every shader's global key (`emit/rayquery.rs` and
/// `emit/sites/plan.rs` for inline ray-query sites, `emit/alike.rs` for
/// `by_hash::ALIKE`, `emit/own_bits.rs` for wave64 CS > 32 threads on wave32
/// hosts, `emit/bitcode/pairs.rs` for `Rule::LanePairs`, `emit/intersect.rs`
/// for BVH ray-intersection opcodes, `emit/lower/perm.rs` for `v_perm_b32` /
/// `v_movrel*`, and `emit/counted.rs` for shaders with backward branches).
pub(crate) const SCOPED_ALIKE: &str = include_str!("emit/alike.rs");
pub(crate) const SCOPED_OWN_BITS: &str = include_str!("emit/own_bits.rs");
pub(crate) const SCOPED_RAYQUERY: &str = include_str!("emit/rayquery.rs");
pub(crate) const SCOPED_SITES_PLAN: &str = include_str!("emit/sites/plan.rs");
pub(crate) const SCOPED_PAIRS: &str = include_str!("emit/bitcode/pairs.rs");
pub(crate) const SCOPED_INTERSECT: &str = include_str!("emit/intersect.rs");
pub(crate) const SCOPED_PERM: &str = include_str!("emit/lower/perm.rs");
pub(crate) const SCOPED_COUNTED: &str = include_str!("emit/counted.rs");

/// The translator's core sources: the files whose code [`SOURCES`] is the
/// digest of (`build.rs` lists the same files; `tests/sources.rs` checks).
///
/// Excluded here (all verified in `tests/sources.rs`):
/// - Data files of rules by hash (`emit/by_hash/*.rs`, `emit/sites/table.rs`):
///   keyed per program via [`emit::rules_for`].
/// - Scoped subsystem implementations ([`scoped_sources`]): keyed per matching
///   program inside [`emit::rules_for`].
/// - Auxiliary/test/non-translator sources ([`aux_sources`]): never executed
///   by [`emit::translate`] or [`emit::translate_quad_masked`].
pub fn sources() -> &'static [&'static str] {
    &[
        include_str!("bvh.rs"),
        include_str!("dxbc.rs"),
        include_str!("dxil.rs"),
        include_str!("emit/bitcode.rs"),
        include_str!("emit/bitcode/opt.rs"),
        include_str!("emit/bitcode/opt/guarded_facts.rs"),
        include_str!("emit/by_hash.rs"),
        include_str!("emit/container.rs"),
        include_str!("emit/halves.rs"),
        include_str!("emit/lower.rs"),
        include_str!("emit/made.rs"),
        include_str!("emit/mod.rs"),
        include_str!("emit/sampler.rs"),
        include_str!("emit/shader.rs"),
        include_str!("emit/sites.rs"),
        include_str!("emit/threading.rs"),
        include_str!("emit/wave.rs"),
        include_str!("gfx10/fields.rs"),
        include_str!("gfx10/mod.rs"),
        include_str!("gfx10/opcodes.rs"),
        include_str!("gfx10/sp3.rs"),
        include_str!("io.rs"),
        include_str!("ir.rs"),
        include_str!("lib.rs"),
        include_str!("native.rs"),
        include_str!("resource.rs"),
        include_str!("spill.rs"),
        include_str!("structure.rs"),
    ]
}

/// Optional translation subsystems hashed per-program in [`emit::rules_for`]
/// rather than globally in [`sources`].
pub fn scoped_sources() -> &'static [&'static str] {
    &[
        SCOPED_ALIKE,
        SCOPED_OWN_BITS,
        SCOPED_RAYQUERY,
        SCOPED_SITES_PLAN,
        SCOPED_PAIRS,
        SCOPED_INTERSECT,
        SCOPED_PERM,
        SCOPED_COUNTED,
    ]
}

/// Crate source files outside shader translation (`emit::translate` /
/// `emit::translate_quad_masked`): offline tests, host D3D12 test runner,
/// DXIL validator wrapper, the synthetic geometry shader `rect_list_gs`, the
/// translations of `emit/partial_wave_tests.rs`, and
/// `ir.rs`'s tests (`ir/tests.rs`, compiled by tests only).
pub fn aux_sources() -> &'static [&'static str] {
    &[
        include_str!("emit/buffer_tests.rs"),
        include_str!("emit/host.rs"),
        include_str!("emit/partial_wave_tests.rs"),
        include_str!("emit/rect.rs"),
        include_str!("emit/tail_tests.rs"),
        include_str!("emit/validator.rs"),
        include_str!("ir/tests.rs"),
    ]
}

/// The switches the translation of a shader reads (`LARP_...`): part of
/// what a kept translation was made with.
pub const SWITCHES: &[&str] = &[
    "LARP_BVH_FENCES",
    "LARP_COHERENT_VIEWS",
    "LARP_DEFER_DISCARDS",
    "LARP_HEAP_FIRST_LANE",
    "LARP_HOST_WAVE",
    "LARP_JOIN_EDGES",
    "LARP_LOOP_EXIT",
    "LARP_LOOP_REPORT",
    "LARP_MESH_EDGE_FLAGS",
    "LARP_PS_KEEP_WATERFALL",
    "LARP_RAW_CLAMP",
    "LARP_SHADER_LOOP_LIMIT",
    "LARP_SHADER_OPT",
];

#[cfg(test)]
#[path = "../src_hash.rs"]
mod src_hash;

#[cfg(test)]
mod src_hash_tests {
    use super::src_hash::{canonical, digest};

    /// The files build.rs keys on, in its order (`SOURCE_LIST`; that they
    /// are `sources()`, `tests/sources.rs`).
    fn keyed() -> Vec<std::path::PathBuf> {
        super::SOURCE_LIST.split(';').map(std::path::PathBuf::from).collect()
    }

    #[test]
    fn the_key_is_the_digest_of_the_sources_as_they_are() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let files = keyed();
        assert!(files.iter().any(|f| f.ends_with("emit/lower.rs")));
        assert!(!files.iter().any(|f| f.ends_with("emit/rayquery.rs")), "scoped sources are keyed per program");
        assert!(!files.iter().any(|f| f.to_string_lossy().replace('\\', "/").contains("emit/by_hash/")));
        assert_eq!(digest(root, &files).unwrap(), super::SOURCES);
    }

    const CODE: &str = "pub fn f(a: u32) -> u32 {\n    a + 1\n}\n";

    #[test]
    fn comments_doc_comments_and_layout_do_not_count() {
        let commented = "//! The module.\n\n/// Adds one.\npub fn f(a: u32) -> u32 { // here\n    /* the sum */ a\n        + 1\n}\n";
        assert_eq!(canonical(commented).unwrap(), canonical(CODE).unwrap());
    }

    #[test]
    fn test_only_items_do_not_count() {
        let tested = format!(
            "{CODE}#[cfg(test)]\nmod tests {{\n    #[test]\n    fn t() {{ assert_eq!(super::f(1), 2); }}\n}}\n\
             #[cfg(test)]\nconst N: usize = 3;\nstruct S;\nimpl S {{\n    #[cfg(test)]\n    fn only_in_tests() {{}}\n}}\n"
        );
        let plain = format!("{CODE}struct S;\nimpl S {{}}\n");
        assert_eq!(canonical(&tested).unwrap(), canonical(&plain).unwrap());
    }

    #[test]
    fn code_counts() {
        let base = canonical(CODE).unwrap();
        assert_ne!(canonical("pub fn f(a: u32) -> u32 {\n    a + 2\n}\n").unwrap(), base);
        assert_ne!(canonical("pub fn f(a: u32) -> u32 {\n    a - 1\n}\n").unwrap(), base);
        assert_ne!(canonical("pub fn g(a: u32) -> u32 {\n    a + 1\n}\n").unwrap(), base);
        assert_ne!(canonical("fn h(a: &mut u32) { *a += 1; }").unwrap(), canonical("fn h(a: &mut u32) { *a -= 1; }").unwrap());
        // A string's contents count, a doc comment's do not.
        assert_ne!(canonical("const S: &str = \"a\";").unwrap(), canonical("const S: &str = \"b\";").unwrap());
        assert_eq!(canonical("/// a\nconst S: u8 = 1;").unwrap(), canonical("/// b\nconst S: u8 = 1;").unwrap());
    }

    #[test]
    fn other_conditions_than_test_count() {
        let plain = canonical("fn f() {}\n").unwrap();
        assert_ne!(canonical("fn f() {}\n#[cfg(not(test))]\nfn g() {}\n").unwrap(), plain);
        assert_ne!(canonical("fn f() {}\n#[cfg(all(test, windows))]\nfn g() {}\n").unwrap(), plain);
        assert_ne!(canonical("fn f() {}\n#[cfg_attr(test, allow(dead_code))]\nfn g() {}\n").unwrap(), plain);
    }

    /// Every file the key is made of parses (one that did not would go in
    /// as its text, `digest`, and a comment in it would count). The rules'
    /// data files are expressions `include!`d where they are read, not files.
    #[test]
    fn every_keyed_file_parses() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let files = keyed();
        for file in &files {
            let text = std::fs::read_to_string(root.join(file)).unwrap();
            assert!(canonical(&text).is_ok(), "{} does not parse", file.display());
        }
        assert!(files.len() > 20, "{} files", files.len());
        assert_eq!(super::SOURCES.len(), 64);
        assert_eq!(super::SOURCE_FILES.parse::<usize>().unwrap(), files.len());
    }
}

