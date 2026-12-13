//! The dependency graph of the workspace, as `Cargo.lock` records it.
//!
//! A lock file lists every package of the resolved graph under its real package name,
//! together with the packages it depends on. That makes it a better witness than a
//! manifest. Each property below was measured with cargo 1.102.0-nightly (2026-12-11):
//!
//! * a dependency that a manifest renames (`alias = { package = "real-name", path = ".." }`)
//!   is recorded under `real-name`, so no alias can hide an edge;
//! * normal, build and development dependencies are all recorded, and so are
//!   dependencies that apply to one target platform only;
//! * a cycle through development dependencies, which Cargo accepts, is recorded too (a
//!   cycle through normal dependencies is refused by Cargo before any lock is written).
//!
//! Packages are identified by name alone. A name that occurs more than once in a lock
//! file (two versions of one registry crate) merges into one node, which can only
//! over-report an edge and never hide one. Nothing here starts a process or reads
//! anything but the text it is given.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::toml_lite::{parse_string_array, unquote, Toml};

/// An edge of the graph: the first package depends on the second.
pub type Edge = (String, String);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockGraph {
    /// Package name to the names of the packages it lists as dependencies.
    dependencies: BTreeMap<String, BTreeSet<String>>,
}

/// The package name at the start of a lock `dependencies` entry. Cargo writes `name`,
/// `name version` or `name version (source)`, depending on how much is needed to tell
/// packages apart.
fn dependency_name(entry: &str) -> Result<String, String> {
    let name = entry.split_whitespace().next().unwrap_or("");
    let is_package_name = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    if is_package_name {
        Ok(name.to_owned())
    } else {
        Err(format!(
            "the entry `{entry}` does not start with a package name"
        ))
    }
}

impl LockGraph {
    /// Reads the `[[package]]` tables of a lock file. Text it cannot trust is refused: a
    /// lock without packages, a package without a name, a `dependencies` value that is
    /// not an array of plain strings, an entry that does not start with a package name.
    /// A reader that shrugged such input off would hand back an empty graph, and every
    /// "no forbidden edge" verdict on an empty graph is true for the wrong reason.
    pub fn parse(lock: &str) -> Result<LockGraph, String> {
        let toml = Toml::parse(lock);
        let mut graph = LockGraph::default();
        for table in toml.tables_named("package") {
            let name = table
                .get("name")
                .and_then(unquote)
                .filter(|name| !name.is_empty())
                .ok_or_else(|| "a [[package]] table has no `name` string".to_owned())?;
            let listed = graph.dependencies.entry(name.clone()).or_default();
            let Some(raw) = table.get("dependencies") else {
                continue;
            };
            let entries = parse_string_array(raw).ok_or_else(|| {
                format!("package `{name}`: `dependencies` is not an array of strings: {raw}")
            })?;
            for entry in entries {
                let dependency =
                    dependency_name(&entry).map_err(|why| format!("package `{name}`: {why}"))?;
                listed.insert(dependency);
            }
        }
        if graph.dependencies.is_empty() {
            return Err("the lock file lists no [[package]] table".to_owned());
        }
        Ok(graph)
    }

    pub fn has_package(&self, name: &str) -> bool {
        self.dependencies.contains_key(name)
    }

    /// The packages that `name` lists as direct dependencies.
    pub fn dependencies_of(&self, name: &str) -> BTreeSet<String> {
        self.dependencies.get(name).cloned().unwrap_or_default()
    }

    /// The packages that list `name` as a direct dependency.
    pub fn dependents_of(&self, name: &str) -> BTreeSet<String> {
        self.dependencies
            .iter()
            .filter(|(_, listed)| listed.contains(name))
            .map(|(dependent, _)| dependent.clone())
            .collect()
    }

    /// Every edge whose two ends are both among `names`.
    pub fn edges_among(&self, names: &[&str]) -> BTreeSet<Edge> {
        self.dependencies
            .iter()
            .filter(|(from, _)| names.contains(&from.as_str()))
            .flat_map(|(from, listed)| {
                listed
                    .iter()
                    .filter(|to| names.contains(&to.as_str()))
                    .map(move |to| (from.clone(), to.clone()))
            })
            .collect()
    }

    /// For each of `targets` that `from` reaches through one or more edges, the shortest
    /// chain of packages that gets there. A chain starts with `from` and ends with the
    /// target.
    pub fn chains_from(&self, from: &str, targets: &[&str]) -> Vec<Vec<String>> {
        let mut parent: BTreeMap<String, String> = BTreeMap::new();
        let mut seen: BTreeSet<String> = BTreeSet::from([from.to_owned()]);
        let mut queue: VecDeque<String> = VecDeque::from([from.to_owned()]);
        while let Some(current) = queue.pop_front() {
            for next in self.dependencies_of(&current) {
                if seen.insert(next.clone()) {
                    parent.insert(next.clone(), current.clone());
                    queue.push_back(next);
                }
            }
        }
        targets
            .iter()
            .filter(|target| **target != from && parent.contains_key(**target))
            .map(|target| {
                let mut current = (*target).to_owned();
                let mut chain = vec![current.clone()];
                while let Some(previous) = parent.get(&current) {
                    chain.push(previous.clone());
                    current = previous.clone();
                }
                chain.reverse();
                chain
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Verdicts. Each returns the problems it found, empty when the graph is acceptable. The
// contract tests and the self-tests call these same functions.
// ---------------------------------------------------------------------------

/// The workspace packages that the lock does not list. A package that is absent has no
/// edges, so every check about it would pass for the wrong reason; the graph cannot be
/// judged until this list is empty.
pub fn missing_packages(graph: &LockGraph, workspace: &[&str]) -> Vec<String> {
    workspace
        .iter()
        .filter(|name| !graph.has_package(name))
        .map(|name| (*name).to_owned())
        .collect()
}

/// How the edges between workspace packages differ from the `allowed` table: edges the
/// lock records that the table does not list, and edges the table lists that the lock
/// does not record.
pub fn edge_table_problems(
    graph: &LockGraph,
    workspace: &[&str],
    allowed: &[(&str, &str)],
) -> Vec<String> {
    let present = graph.edges_among(workspace);
    let permitted: BTreeSet<Edge> = allowed
        .iter()
        .map(|(from, to)| ((*from).to_owned(), (*to).to_owned()))
        .collect();
    let mut problems = Vec::new();
    for (from, to) in present.difference(&permitted) {
        problems.push(format!(
            "`{from}` depends on `{to}`, which the allowed-edge table does not list"
        ));
    }
    for (from, to) in permitted.difference(&present) {
        problems.push(format!(
            "the allowed-edge table lists `{from}` -> `{to}`, which the lock does not record"
        ));
    }
    problems
}

/// The members of `forbidden` that `root` reaches directly or through any chain of
/// dependencies, each reported with the chain that gets there.
pub fn forbidden_reach_problems(graph: &LockGraph, root: &str, forbidden: &[&str]) -> Vec<String> {
    graph
        .chains_from(root, forbidden)
        .into_iter()
        .map(|chain| format!("reaches a forbidden package: {}", chain.join(" -> ")))
        .collect()
}

/// The workspace packages that `leaf` depends on directly. A leaf has none.
pub fn leaf_problems(graph: &LockGraph, leaf: &str, workspace: &[&str]) -> Vec<String> {
    graph
        .dependencies_of(leaf)
        .into_iter()
        .filter(|dependency| workspace.contains(&dependency.as_str()))
        .map(|dependency| format!("`{leaf}` depends on the workspace package `{dependency}`"))
        .collect()
}

/// The packages that depend directly on `package`.
pub fn dependent_problems(graph: &LockGraph, package: &str) -> Vec<String> {
    graph
        .dependents_of(package)
        .into_iter()
        .map(|dependent| format!("`{dependent}` depends on `{package}`"))
        .collect()
}
