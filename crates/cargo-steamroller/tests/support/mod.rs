//! Shared, deterministic helpers for the repository-contract tests.
//!
//! Nothing in here touches the network, the clock or random state. The readers
//! understand exactly the shapes that Cargo manifests, the lock file, toolchain files and
//! GitHub workflow files take in this repository. They are exercised by
//! `helper_selftests.rs`, so a wrong helper cannot masquerade as a wrong deliverable.

#![allow(dead_code)]

pub mod lock_graph;
pub mod text;
pub mod toml_lite;
pub mod yaml_lite;

use std::fs;
use std::path::{Path, PathBuf};

use toml_lite::Value;

/// The three workspace members, exactly as the root manifest must list them.
pub const MEMBER_DIRS: [&str; 3] = [
    "crates/steamroller",
    "crates/steamroller-macros",
    "crates/cargo-steamroller",
];

/// Root of the checkout: two levels above the `cargo-steamroller` package.
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("the package directory sits two levels below the repository root")
        .to_path_buf()
}

/// Reads a repository file as UTF-8. Panics with a message that names the file, so a
/// missing deliverable reads as "this file is required" rather than as an io error.
pub fn read_repo_file(rel: &str) -> String {
    let path = repo_root().join(rel);
    fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("required file `{rel}` could not be read: {err}"))
}

pub fn repo_file_exists(rel: &str) -> bool {
    repo_root().join(rel).is_file()
}

/// Every regular file below `root`, sorted, skipping symlinks and any directory whose
/// name is listed in `skip_dirs`.
pub fn walk_files(root: &Path, skip_dirs: &[&str]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                let name = entry.file_name();
                if skip_dirs.iter().any(|skip| name == *skip) {
                    continue;
                }
                pending.push(entry.path());
            } else if kind.is_file() {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    files
}

/// Every `*.rs` file below `crates/<member>/src`, as `(member directory name, path)`.
pub fn crate_source_files() -> Vec<(String, PathBuf)> {
    let crates_dir = repo_root().join("crates");
    let mut found = Vec::new();
    let Ok(members) = fs::read_dir(&crates_dir) else {
        return found;
    };
    let mut member_dirs: Vec<PathBuf> = members
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    member_dirs.sort();
    for member in member_dirs {
        let name = member
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        for file in walk_files(&member.join("src"), &[]) {
            if file.extension().is_some_and(|ext| ext == "rs") {
                found.push((name.clone(), file));
            }
        }
    }
    found
}

/// Source text with block comments, line comments, blank lines and inner attributes
/// (`#![...]`) removed. What remains is the code that actually declares something.
pub fn code_lines(source: &str) -> Vec<String> {
    let mut without_blocks = String::new();
    let mut rest = source;
    loop {
        match rest.find("/*") {
            Some(start) => {
                without_blocks.push_str(&rest[..start]);
                match rest[start + 2..].find("*/") {
                    Some(end) => rest = &rest[start + 2 + end + 2..],
                    None => break,
                }
            }
            None => {
                without_blocks.push_str(rest);
                break;
            }
        }
    }
    without_blocks
        .lines()
        .map(|line| line.find("//").map_or(line, |cut| &line[..cut]))
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("#!["))
        .map(str::to_owned)
        .collect()
}

/// `nightly` or a dated nightly (see `is_dated_nightly_channel`), nothing else.
pub fn is_nightly_channel(channel: &str) -> bool {
    channel == "nightly" || is_dated_nightly_channel(channel)
}

/// `nightly-YYYY-MM-DD` with a real calendar date, nothing else. This is what a
/// toolchain pin has to be: the floating `nightly` names a different compiler every day,
/// so a pin that says only that pins nothing.
pub fn is_dated_nightly_channel(channel: &str) -> bool {
    let Some(date) = channel.strip_prefix("nightly-") else {
        return false;
    };
    let parts: Vec<&str> = date.split('-').collect();
    let [year, month, day] = parts[..] else {
        return false;
    };
    let digits = |s: &str, len: usize| s.len() == len && s.bytes().all(|b| b.is_ascii_digit());
    if !(digits(year, 4) && digits(month, 2) && digits(day, 2)) {
        return false;
    }
    match (year.parse(), month.parse(), day.parse()) {
        (Ok(year), Ok(month), Ok(day)) => is_calendar_date(year, month, day),
        _ => false,
    }
}

/// True when `year`-`month`-`day` is a day of the Gregorian calendar.
fn is_calendar_date(year: u32, month: u32, day: u32) -> bool {
    let leap_year =
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap_year => 29,
        2 => 28,
        _ => return false,
    };
    (1..=days_in_month).contains(&day)
}

/// `MAJOR.MINOR.PATCH` with numeric parts, optionally followed by a pre-release or build
/// suffix.
fn is_semver_core(version: &str) -> bool {
    let core = version.split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Why the resolved `version` values in `versions` (a label per package) are not one
/// shared semantic version, or `None` when they are. An absent or malformed version is a
/// problem in its own right: otherwise three absent versions would count as equal.
pub fn lockstep_problem(versions: &[(String, Value)]) -> Option<String> {
    let mut resolved: Vec<(&str, &str)> = Vec::new();
    for (label, value) in versions {
        match value {
            Value::Str(version) if is_semver_core(version) => resolved.push((label, version)),
            other => {
                return Some(format!(
                    "{label}: the effective `version` must be a MAJOR.MINOR.PATCH string, \
                     found {other:?}"
                ))
            }
        }
    }
    let Some((_, first)) = resolved.first().copied() else {
        return Some("there are no package versions to compare".to_owned());
    };
    resolved
        .iter()
        .any(|(_, version)| *version != first)
        .then(|| {
            let listing: Vec<String> = resolved
                .iter()
                .map(|(label, version)| format!("{label} = {version}"))
                .collect();
            format!(
                "the packages must resolve one shared version, found {}",
                listing.join(", ")
            )
        })
}
