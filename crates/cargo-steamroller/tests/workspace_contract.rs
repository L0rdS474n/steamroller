//! The workspace skeleton: one virtual manifest, three crates, a pinned nightly
//! toolchain and nothing else (AC-1, AC-2, the manifest half of AC-5, AC-10, K3), with the
//! gag banner (AG1) on the crate documentation that is, in this slice, the crates' content.
//!
//! Manifests are read as text and interpreted by the small reader in
//! `support::toml_lite`, following `workspace = true` inheritance. The tests therefore
//! assert what Cargo will see, not one particular way of writing it. Everything is
//! read from the checkout: no process is started, no network is used.
//!
//! The dependency-graph tests at the end of the file read `Cargo.lock` instead of the
//! manifests. The lock lists every edge under the real package name, so a dependency
//! that a manifest renames cannot hide. The name-keyed checks on manifest dependency
//! tables stay as cheap early signals; the lock is the authority.
//!
//! Placement (ADR-Lite-S1-02): this suite checks the whole repository, yet it lives in
//! `crates/cargo-steamroller/tests/`. The virtual workspace has no root `tests/`
//! directory and exactly three members, and there is no fourth, development-only crate
//! to hold it. Tests of one package that read files outside it cross a package boundary;
//! that is an exception accepted for slices 1 to 4, and slice 5 (tarball hygiene)
//! revisits it.

use std::fs;

mod support;
use support::lock_graph::{
    dependent_problems, edge_table_problems, forbidden_reach_problems, leaf_problems,
    missing_packages, LockGraph,
};
use support::text::missing_banner_phrases;
use support::toml_lite::{
    declares_package_key, package_value, parse_string_array, unquote, Toml, Value,
};
use support::{
    code_lines, crate_source_files, is_dated_nightly_channel, lockstep_problem, read_repo_file,
    repo_file_exists, repo_root, walk_files, MEMBER_DIRS,
};

const FORBIDDEN_PROC_MACRO_STACK: [&str; 4] = ["syn", "quote", "proc-macro2", "proc_macro2"];

fn root_manifest() -> Toml {
    Toml::parse(&read_repo_file("Cargo.toml"))
}

fn member_manifest(dir: &str) -> Toml {
    Toml::parse(&read_repo_file(&format!("{dir}/Cargo.toml")))
}

fn directory_name(dir: &str) -> &str {
    dir.rsplit('/').next().unwrap_or(dir)
}

fn toolchain_table() -> Toml {
    Toml::parse(&read_repo_file("rust-toolchain.toml"))
}

/// Names of every dependency a manifest declares, in any dependency table.
fn dependency_names(manifest: &Toml) -> Vec<String> {
    const KINDS: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];
    let clean = |raw: &str| raw.trim_matches(['"', '\'']).to_owned();
    let mut names = Vec::new();
    for table in &manifest.tables {
        let segments: Vec<&str> = table.name.split('.').collect();
        let Some(position) = segments.iter().position(|segment| KINDS.contains(segment)) else {
            continue;
        };
        match segments.get(position + 1) {
            Some(dependency) => names.push(clean(dependency)),
            None => names.extend(
                table
                    .entries
                    .iter()
                    .map(|(key, _)| clean(key.split('.').next().unwrap_or(key))),
            ),
        }
    }
    names
}

// ---------------------------------------------------------------------------
// AC-1 — workspace shape
// ---------------------------------------------------------------------------

/// Given the root Cargo.toml
/// When it is read
/// Then it is a virtual manifest: a `[workspace]` table and no `[package]` table.
#[test]
fn root_manifest_is_a_virtual_workspace_without_a_package_table() {
    let root = root_manifest();
    assert!(
        root.has_table("workspace"),
        "the root Cargo.toml must contain a [workspace] table"
    );
    assert!(
        !root.has_table("package"),
        "the root Cargo.toml must be a virtual manifest: it must not contain a [package] table"
    );
}

/// Given the root Cargo.toml
/// When its `[workspace]` table is read
/// Then it selects resolver "2" explicitly.
#[test]
fn root_manifest_selects_resolver_2() {
    let resolver = root_manifest()
        .raw("workspace", "resolver")
        .and_then(unquote);
    assert_eq!(
        resolver.as_deref(),
        Some("2"),
        "[workspace] must set resolver = \"2\""
    );
}

/// Given the root Cargo.toml
/// When its member list is read
/// Then it names exactly the three crates, spelled out (no globs), in any order.
#[test]
fn workspace_members_are_exactly_the_three_crates() {
    let root = root_manifest();
    let raw = root
        .raw("workspace", "members")
        .unwrap_or_else(|| panic!("[workspace] must list `members`"));
    let mut members = parse_string_array(raw)
        .unwrap_or_else(|| panic!("`members` must be an array of plain strings, got: {raw}"));
    members.sort();
    let mut expected: Vec<String> = MEMBER_DIRS.iter().map(|dir| (*dir).to_owned()).collect();
    expected.sort();
    assert_eq!(
        members, expected,
        "[workspace] members must be exactly the three crates"
    );
}

/// Given the three member manifests
/// When their package names are read
/// Then they are `steamroller`, `steamroller-macros` and `cargo-steamroller`, each named
/// after its directory.
#[test]
fn member_packages_are_named_after_their_directories() {
    for dir in MEMBER_DIRS {
        let name = member_manifest(dir)
            .raw("package", "name")
            .and_then(unquote);
        assert_eq!(
            name.as_deref(),
            Some(directory_name(dir)),
            "{dir}/Cargo.toml must name its package `{}`",
            directory_name(dir)
        );
    }
}

/// Given the macros crate manifest
/// When its `[lib]` table is read
/// Then `proc-macro = true`.
#[test]
fn macros_crate_is_a_proc_macro_library() {
    let manifest = member_manifest("crates/steamroller-macros");
    let flag = ["proc-macro", "proc_macro"]
        .into_iter()
        .find_map(|key| manifest.raw("lib", key));
    assert_eq!(
        flag.map(str::trim),
        Some("true"),
        "crates/steamroller-macros/Cargo.toml must declare `[lib]` with `proc-macro = true`"
    );
}

/// Given the tool crate
/// When its binary target is worked out
/// Then the binary is literally named `cargo-steamroller` and has a `main.rs`, which is
/// what makes `cargo steamroller` resolvable.
#[test]
fn tool_package_builds_a_binary_named_cargo_steamroller() {
    let manifest = member_manifest("crates/cargo-steamroller");
    let explicit_bins: Vec<String> = manifest
        .tables_named("bin")
        .filter_map(|table| table.get("name").and_then(unquote))
        .collect();
    let binary_names = if explicit_bins.is_empty() {
        manifest
            .raw("package", "name")
            .and_then(unquote)
            .into_iter()
            .collect()
    } else {
        explicit_bins
    };
    assert!(
        binary_names.iter().any(|name| name == "cargo-steamroller"),
        "the tool crate must build a binary named `cargo-steamroller`, found {binary_names:?}"
    );
    assert!(
        repo_file_exists("crates/cargo-steamroller/src/main.rs"),
        "crates/cargo-steamroller/src/main.rs must be the binary's entry point"
    );
}

/// Given the generated Cargo.lock
/// When its packages are listed
/// Then they are the three workspace crates and nothing else: the skeleton has no
/// external dependency, so it builds and tests offline.
#[test]
fn cargo_lock_lists_exactly_the_three_workspace_packages_and_nothing_else() {
    let lock = Toml::parse(&read_repo_file("Cargo.lock"));
    let mut names: Vec<String> = lock
        .tables_named("package")
        .filter_map(|table| table.get("name").and_then(unquote))
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["cargo-steamroller", "steamroller", "steamroller-macros"],
        "Cargo.lock must contain the three workspace packages and no external dependency"
    );
}

/// Given the repository's .gitignore
/// When it is read
/// Then it does not hide Cargo.lock, which is committed.
#[test]
fn cargo_lock_is_not_ignored_by_git() {
    let ignore = read_repo_file(".gitignore");
    let hiding: Vec<&str> = ignore
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter(|line| {
            matches!(
                *line,
                "Cargo.lock" | "/Cargo.lock" | "**/Cargo.lock" | "*.lock" | "/*.lock"
            )
        })
        .collect();
    assert!(
        hiding.is_empty(),
        ".gitignore must not ignore Cargo.lock, found {hiding:?}"
    );
}

// ---------------------------------------------------------------------------
// AC-2 — toolchain pin
// ---------------------------------------------------------------------------

/// Given rust-toolchain.toml
/// When its channel is read
/// Then it is a dated `nightly-YYYY-MM-DD` with a real calendar date: not the floating
/// `nightly`, which names a different compiler every day, and never a release number.
/// Which date is pinned is not decided here, only that a date is.
#[test]
fn toolchain_pins_a_nightly_channel() {
    let channel = toolchain_table()
        .raw("toolchain", "channel")
        .and_then(unquote)
        .unwrap_or_else(|| panic!("rust-toolchain.toml must set `channel` in [toolchain]"));
    assert!(
        is_dated_nightly_channel(&channel),
        "channel `{channel}` must be a dated `nightly-YYYY-MM-DD` with a real calendar date; \
         the floating `nightly` is not a pin (it names a different compiler every day) and \
         a release number such as 1.102.0 is not a nightly pin"
    );
}

/// Given rust-toolchain.toml
/// When its components are read
/// Then rustfmt and clippy are requested, so fmt and clippy gates work on a fresh machine.
#[test]
fn toolchain_requests_rustfmt_and_clippy() {
    let toolchain = toolchain_table();
    let raw = toolchain
        .raw("toolchain", "components")
        .unwrap_or_else(|| panic!("[toolchain] must list `components`"));
    let components = parse_string_array(raw)
        .unwrap_or_else(|| panic!("`components` must be an array of plain strings, got: {raw}"));
    for needed in ["rustfmt", "clippy"] {
        assert!(
            components.iter().any(|component| component == needed),
            "[toolchain] components must include `{needed}`, found {components:?}"
        );
    }
}

/// Given rust-toolchain.toml
/// When its profile is read
/// Then it is "minimal".
#[test]
fn toolchain_uses_the_minimal_profile() {
    let profile = toolchain_table()
        .raw("toolchain", "profile")
        .and_then(unquote);
    assert_eq!(
        profile.as_deref(),
        Some("minimal"),
        "[toolchain] must set profile = \"minimal\""
    );
}

// ---------------------------------------------------------------------------
// AC-5 (manifests), K3, key manifest decisions
// ---------------------------------------------------------------------------

/// Given every package manifest
/// When the effective license is resolved (written out or inherited)
/// Then it is the SPDX expression `WTFPL`.
#[test]
fn every_package_declares_the_wtfpl_license() {
    let root = root_manifest();
    for dir in MEMBER_DIRS {
        let license = package_value(&member_manifest(dir), &root, "license");
        assert_eq!(
            license,
            Value::Str("WTFPL".to_owned()),
            "{dir}: the effective license must be `WTFPL`, written out or inherited from \
             [workspace.package]"
        );
    }
}

/// Given every package manifest
/// When the effective `publish` setting is resolved
/// Then it is `false`: nothing in this workspace can be published by accident (K3).
#[test]
fn every_package_is_marked_unpublishable() {
    let root = root_manifest();
    for dir in MEMBER_DIRS {
        let publish = package_value(&member_manifest(dir), &root, "publish");
        let unpublishable = publish == Value::Bool(false)
            || matches!(&publish, Value::Raw(raw) if raw.replace(' ', "") == "[]");
        assert!(
            unpublishable,
            "{dir}: the effective `publish` must be false, found {publish:?}"
        );
    }
}

/// Given every package manifest
/// When the effective edition is resolved
/// Then it is 2021.
#[test]
fn every_package_uses_edition_2021() {
    let root = root_manifest();
    for dir in MEMBER_DIRS {
        let edition = package_value(&member_manifest(dir), &root, "edition");
        assert_eq!(
            edition,
            Value::Str("2021".to_owned()),
            "{dir}: the effective edition must be 2021"
        );
    }
}

/// Given every package manifest and the workspace package table
/// When the effective `version` of each package is resolved (written out or inherited)
/// Then all three resolve the same MAJOR.MINOR.PATCH version. The facade and the macros
/// crate are one product (design D1), so the facade can require exactly the macros
/// version it was built with only while the packages move in lockstep. The version has
/// to be stated, written out or inherited: a manifest that leaves it out (Cargo then
/// assumes 0.0.0) does not count, as with edition, license and publish above.
#[test]
fn all_three_packages_resolve_the_same_version() {
    let root = root_manifest();
    let versions: Vec<(String, Value)> = MEMBER_DIRS
        .iter()
        .map(|dir| {
            (
                (*dir).to_owned(),
                package_value(&member_manifest(dir), &root, "version"),
            )
        })
        .collect();
    let problem = lockstep_problem(&versions);
    assert!(problem.is_none(), "{}", problem.unwrap_or_default());
}

/// Given every package manifest and the workspace package table
/// When their keys are listed
/// Then neither `authors` (privacy) nor `rust-version` (the toolchain is nightly-only)
/// is declared anywhere.
#[test]
fn manifests_omit_authors_and_rust_version() {
    let root = root_manifest();
    for dir in MEMBER_DIRS {
        let manifest = member_manifest(dir);
        for omitted in ["authors", "rust-version"] {
            assert!(
                !declares_package_key(&manifest, &root, omitted),
                "{dir}: `{omitted}` must be omitted"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// AC-10 — the skeleton carries no feature logic
// ---------------------------------------------------------------------------

/// Given the macros crate source
/// When it is read
/// Then it exports no proc macro of any kind and holds documentation only.
#[test]
fn macros_crate_source_exports_nothing() {
    let source = read_repo_file("crates/steamroller-macros/src/lib.rs");
    let compact: String = source.chars().filter(|c| !c.is_whitespace()).collect();
    for attribute in [
        "#[proc_macro]",
        "#[proc_macro_attribute",
        "#[proc_macro_derive",
    ] {
        assert!(
            !compact.contains(attribute),
            "crates/steamroller-macros/src/lib.rs must not contain `{attribute}`"
        );
    }
    let code = code_lines(&source);
    assert!(
        code.is_empty(),
        "crates/steamroller-macros/src/lib.rs must hold documentation only, found: {code:?}"
    );
}

/// Given the facade crate source
/// When it is read
/// Then it declares no item at all: crate documentation only, nothing public.
#[test]
fn facade_crate_source_exports_nothing() {
    let source = read_repo_file("crates/steamroller/src/lib.rs");
    let code = code_lines(&source);
    assert!(
        code.is_empty(),
        "crates/steamroller/src/lib.rs must hold crate documentation only, found: {code:?}"
    );
}

/// The inner documentation of a crate root: its `//!` lines and its `/*! ... */` blocks.
/// In this slice that is all a crate root holds, and it is what rustdoc shows as the front
/// page of the crate.
fn inner_documentation(source: &str) -> String {
    let mut docs = String::new();
    for line in source.lines() {
        if let Some(text) = line.trim_start().strip_prefix("//!") {
            docs.push_str(text);
            docs.push('\n');
        }
    }
    let mut rest = source;
    while let Some(start) = rest.find("/*!") {
        let body = &rest[start + 3..];
        let end = body.find("*/").unwrap_or(body.len());
        // Block documentation is usually decorated with a `*` at the start of each line.
        for line in body[..end].lines() {
            let line = line.trim_start();
            docs.push_str(line.strip_prefix('*').unwrap_or(line));
            docs.push('\n');
        }
        rest = &body[(end + 2).min(body.len())..];
    }
    docs
}

/// What the crate documentation of `source` lacks of the gag banner, if it lacks any.
fn crate_banner_problem(source: &str) -> Option<String> {
    let missing = missing_banner_phrases(&inner_documentation(source));
    (!missing.is_empty()).then(|| {
        format!(
            "the crate documentation (`//!`) must make the gag unmistakable (AG1): both the \
             word `joke` and the exact phrase `not for production` are required, and \
             {missing:?} is missing"
        )
    })
}

/// Given the facade crate source
/// When its crate documentation is read
/// Then it carries the gag banner: a joke, not for production. In this slice the
/// documentation is the whole crate, and a straight-faced one would make the crate itself
/// a straight-faced surface (AG1).
#[test]
fn facade_crate_documentation_carries_the_joke_banner() {
    let problem = crate_banner_problem(&read_repo_file("crates/steamroller/src/lib.rs"));
    assert!(
        problem.is_none(),
        "crates/steamroller/src/lib.rs: {}",
        problem.unwrap_or_default()
    );
}

/// Given the macros crate source
/// When its crate documentation is read
/// Then it carries the gag banner, as the facade's does.
#[test]
fn macros_crate_documentation_carries_the_joke_banner() {
    let problem = crate_banner_problem(&read_repo_file("crates/steamroller-macros/src/lib.rs"));
    assert!(
        problem.is_none(),
        "crates/steamroller-macros/src/lib.rs: {}",
        problem.unwrap_or_default()
    );
}

/// Dependencies of the crate in `dir` whose name is one of `wanted` (`-` and `_` alike).
fn dependencies_on(dir: &str, wanted: &[&str]) -> Vec<String> {
    dependency_names(&member_manifest(dir))
        .into_iter()
        .filter(|name| wanted.contains(&name.replace('_', "-").as_str()))
        .collect()
}

/// Given the facade manifest
/// When its dependencies are listed
/// Then it does not depend on the macros crate in this slice.
#[test]
fn facade_does_not_depend_on_the_macros_crate() {
    let offending = dependencies_on("crates/steamroller", &["steamroller-macros"]);
    assert!(
        offending.is_empty(),
        "crates/steamroller/Cargo.toml must not depend on steamroller-macros, found {offending:?}"
    );
}

/// Given the tool manifest
/// When its dependencies are listed
/// Then it depends on neither the facade nor the macros crate.
#[test]
fn tool_depends_on_neither_the_facade_nor_the_macros_crate() {
    let offending = dependencies_on(
        "crates/cargo-steamroller",
        &["steamroller", "steamroller-macros"],
    );
    assert!(
        offending.is_empty(),
        "crates/cargo-steamroller/Cargo.toml must depend on neither library crate, \
         found {offending:?}"
    );
}

/// Given every Cargo.toml in the checkout and the lock file
/// When their dependencies are listed
/// Then none of syn, quote or proc-macro2 appears: the proc-macro stack arrives with the
/// feature slice, not with the skeleton.
#[test]
fn no_manifest_or_lock_file_declares_syn_quote_or_proc_macro2() {
    let mut offences = Vec::new();
    for path in walk_files(&repo_root(), &[".git", "target"]) {
        if path.file_name().is_some_and(|name| name == "Cargo.toml") {
            let text = fs::read_to_string(&path).unwrap_or_default();
            for name in dependency_names(&Toml::parse(&text)) {
                if FORBIDDEN_PROC_MACRO_STACK.contains(&name.as_str()) {
                    offences.push(format!("{} depends on {name}", path.display()));
                }
            }
        }
    }
    if repo_file_exists("Cargo.lock") {
        let lock = Toml::parse(&read_repo_file("Cargo.lock"));
        for table in lock.tables_named("package") {
            if let Some(name) = table.get("name").and_then(unquote) {
                if FORBIDDEN_PROC_MACRO_STACK.contains(&name.as_str()) {
                    offences.push(format!("Cargo.lock lists package {name}"));
                }
            }
        }
    }
    assert!(offences.is_empty(), "{offences:#?}");
}

/// Given every crate's source files
/// When they are searched for feature machinery
/// Then none mentions proc_macro, catch_unwind, JSON message formats or process spawning.
/// (The same four patterns as the acceptance grep over `crates/*/src`.)
#[test]
fn no_crate_source_contains_feature_logic() {
    const FEATURE_MACHINERY: [&str; 4] = [
        "proc_macro",
        "catch_unwind",
        "message-format=json",
        "Command::new",
    ];
    let mut offences = Vec::new();
    for (krate, path) in crate_source_files() {
        let text = fs::read_to_string(&path).unwrap_or_default();
        for needle in FEATURE_MACHINERY {
            if text.contains(needle) {
                offences.push(format!("{krate}: {} contains `{needle}`", path.display()));
            }
        }
    }
    assert!(offences.is_empty(), "{offences:#?}");
}

/// What `std` offers for touching files and starting processes, as the acceptance grep
/// names them.
const FILE_AND_PROCESS_NEEDLES: [&str; 6] = [
    "std::fs",
    "fs::",
    "File::",
    "OpenOptions",
    "std::process::Command",
    "Command::",
];

/// The needles of `FILE_AND_PROCESS_NEEDLES` that `source` contains.
fn file_and_process_needles_in(source: &str) -> Vec<&'static str> {
    FILE_AND_PROCESS_NEEDLES
        .iter()
        .copied()
        .filter(|needle| source.contains(needle))
        .collect()
}

/// Given every source file of the tool crate
/// When they are read
/// Then none of them touches the file system or spawns a process. Every file below
/// `crates/cargo-steamroller/src` is searched, not `main.rs` alone: a message module added
/// later could otherwise hide such a call.
#[test]
fn tool_source_neither_touches_files_nor_spawns_processes() {
    assert!(
        repo_file_exists("crates/cargo-steamroller/src/main.rs"),
        "crates/cargo-steamroller/src/main.rs must be the binary's entry point"
    );
    let mut offences = Vec::new();
    for (_, path) in crate_source_files()
        .into_iter()
        .filter(|(krate, _)| krate == "cargo-steamroller")
    {
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("{} could not be read: {err}", path.display()));
        for needle in file_and_process_needles_in(&text) {
            offences.push(format!("{} contains `{needle}`", path.display()));
        }
    }
    assert!(
        offences.is_empty(),
        "no source file of the tool crate may touch the file system or spawn a process:\n{}",
        offences.join("\n")
    );
}

// ---------------------------------------------------------------------------
// The dependency graph, as Cargo.lock records it
// ---------------------------------------------------------------------------

const FACADE: &str = "steamroller";
const MACROS: &str = "steamroller-macros";
const TOOL: &str = "cargo-steamroller";
const WORKSPACE_PACKAGES: [&str; 3] = [FACADE, MACROS, TOOL];

/// The dependency edges between workspace packages that this slice permits, as
/// (dependent, dependency) pairs of real package names. The skeleton has none. The slice
/// that makes the facade re-export the macros crate (design D1) adds `(FACADE, MACROS)`
/// here, and nothing else.
const ALLOWED_EDGES: &[(&str, &str)] = &[];

/// The lock file as a graph, once the graph is known to be complete enough to be judged:
/// a package that the lock does not list has no edges, and every check on it would pass
/// for the wrong reason.
fn workspace_graph() -> LockGraph {
    let graph = LockGraph::parse(&read_repo_file("Cargo.lock"))
        .unwrap_or_else(|why| panic!("Cargo.lock cannot be read as a dependency graph: {why}"));
    let missing = missing_packages(&graph, &WORKSPACE_PACKAGES);
    assert!(
        missing.is_empty(),
        "Cargo.lock must list every workspace package before its dependency edges can be \
         judged; it lists no package named {missing:?}"
    );
    graph
}

/// Given the generated Cargo.lock
/// When the dependency edges between the three workspace packages are listed
/// Then they are exactly the edges in `ALLOWED_EDGES`, none in this slice. The lock
/// records every dependency under its real package name, so a dependency that a manifest
/// renames (`alias = { package = "steamroller-macros", path = ".." }`) shows up here,
/// where the name-keyed manifest checks cannot see it.
#[test]
fn workspace_packages_depend_on_each_other_only_through_the_allowed_edges() {
    let problems = edge_table_problems(&workspace_graph(), &WORKSPACE_PACKAGES, ALLOWED_EDGES);
    assert!(
        problems.is_empty(),
        "the dependency edges between workspace packages differ from ALLOWED_EDGES:\n{}",
        problems.join("\n")
    );
}

/// Given the generated Cargo.lock
/// When everything the tool crate depends on is followed, directly or through any chain
/// of packages
/// Then neither the facade nor the macros crate is reached, however a manifest spells or
/// routes the dependency.
#[test]
fn tool_crate_reaches_neither_library_crate_through_any_chain_of_dependencies() {
    let problems = forbidden_reach_problems(&workspace_graph(), TOOL, &[FACADE, MACROS]);
    assert!(
        problems.is_empty(),
        "{TOOL} must stay independent of both library crates:\n{}",
        problems.join("\n")
    );
}

/// Given the generated Cargo.lock
/// When the dependencies of the macros crate are listed
/// Then none of them is a workspace package: the macros crate is the leaf of the graph.
/// A proc-macro crate that depended on the facade would close a cycle as soon as the
/// facade depends on the macros crate (design D1: the facade re-exports the macros).
/// Cargo refuses that cycle among normal dependencies and accepts it among development
/// dependencies; the lock records both, so the check holds for both.
#[test]
fn macros_crate_is_a_leaf_depending_on_no_workspace_package() {
    let problems = leaf_problems(&workspace_graph(), MACROS, &WORKSPACE_PACKAGES);
    assert!(
        problems.is_empty(),
        "{MACROS} must depend on no workspace package:\n{}",
        problems.join("\n")
    );
}

/// Given the generated Cargo.lock
/// When the packages that depend on the tool crate are listed
/// Then there are none: the tool is an application, not a library to build on.
#[test]
fn no_workspace_package_depends_on_the_tool_crate() {
    let problems = dependent_problems(&workspace_graph(), TOOL);
    assert!(
        problems.is_empty(),
        "nothing may depend on {TOOL}:\n{}",
        problems.join("\n")
    );
}

// ---------------------------------------------------------------------------
// The detectors for the crate documentation and for the tool's sources, exercised on
// synthetic sources, so that a green run can be trusted to have been able to fail.
// ---------------------------------------------------------------------------

mod detector_selftests {
    use super::*;

    /// Given crate documentation with the joke and the phrase `not for production`
    /// When the banner is looked for
    /// Then it is found, in line and block documentation alike, whatever the case.
    #[test]
    fn crate_documentation_with_the_joke_and_not_for_production_is_accepted() {
        for source in [
            "//! A joke.\n//! Not for production.\n",
            "//! # steamroller\n//!\n//! **THIS IS A JOKE, NOT FOR PRODUCTION.**\n#![forbid(unsafe_code)]\n",
            "/*!\n * A joke, and not\n * for production.\n */\n",
            "  //! A joke. Not for production.\n",
        ] {
            assert_eq!(crate_banner_problem(source), None, "must accept {source:?}");
        }
    }

    /// Given crate documentation that is missing the banner, or a banner that is not
    /// documentation
    /// When the banner is looked for
    /// Then each is refused, and the missing half is named.
    #[test]
    fn crate_documentation_without_the_banner_is_refused() {
        for (why, source) in [
            ("no documentation at all", ""),
            ("an empty crate root", "\n"),
            ("a joke only", "//! A joke.\n"),
            ("not for production only", "//! Not for production.\n"),
            (
                "a straight-faced description",
                "//! Production-ready error handling.\n",
            ),
            (
                "a production-ready joke",
                "//! Production-ready, and also a joke.\n",
            ),
            (
                "the banner in an ordinary comment",
                "// A joke. Not for production.\n",
            ),
            (
                "the banner in a string",
                "const BANNER: &str = \"A joke. Not for production.\";\n",
            ),
            (
                "the banner in outer documentation of an item",
                "/// A joke. Not for production.\nfn f() {}\n",
            ),
        ] {
            assert!(crate_banner_problem(source).is_some(), "must refuse {why}");
        }
        let problem = crate_banner_problem("//! A joke.\n").unwrap_or_default();
        assert!(
            problem.contains("not for production"),
            "the problem must name what is missing: {problem}"
        );
    }

    /// Given sources that touch the file system or start a process, in every way the
    /// acceptance grep names, and sources that only print
    /// When they are searched
    /// Then the first kind is found and the second is not.
    #[test]
    fn file_and_process_calls_are_found_and_printing_is_not() {
        for (why, source) in [
            ("an import of std::fs", "use std::fs;\n"),
            ("a call through fs::", "let _ = fs::read(\"x\");\n"),
            ("File::create", "let f = File::create(\"x\");\n"),
            ("OpenOptions", "let o = OpenOptions::new();\n"),
            (
                "an import of the process Command",
                "use std::process::Command;\n",
            ),
            ("a Command call", "let c = Command::new(\"tool\");\n"),
        ] {
            assert!(
                !file_and_process_needles_in(source).is_empty(),
                "must find {why}"
            );
        }
        for source in [
            "fn main() {}\n",
            "eprintln!(\"skeleton only\");\nstd::process::exit(2);\n",
            "use std::process::ExitCode;\n",
            "fn message() -> &'static str { \"a joke, not for production\" }\n",
        ] {
            assert_eq!(
                file_and_process_needles_in(source),
                Vec::<&str>::new(),
                "must not flag {source:?}"
            );
        }
    }
}
