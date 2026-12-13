//! The CI workflow (AC-8): `.github/workflows/ci.yml`.
//!
//! The workflow is read as text with the line-oriented helpers in `support::yaml_lite`.
//! These tests check that the file says the right things; that it also runs green on
//! GitHub is shown by the real run, not by this suite.
//!
//! Each policy below is a function from workflow text to a list of problems. The same
//! function judges the real file and the synthetic workflows at the end of this file, where
//! every way of passing for the wrong reason is written out and must be refused: a step
//! `name:` standing in for a `run:` line, one privileged trigger banned out of many, a
//! permission block that is satisfied at job level only, a publish spelled with a
//! toolchain or a flag in the way, a second workflow file or a local action that no check
//! reads.
//!
//! Placement (ADR-Lite-S1-02): this suite checks the whole repository, yet it lives in
//! `crates/cargo-steamroller/tests/`. The virtual workspace has no root `tests/`
//! directory and exactly three members, and there is no fourth, development-only crate
//! to hold it. Tests of one package that read files outside it cross a package boundary;
//! that is an exception accepted for slices 1 to 4, and slice 5 (tarball hygiene)
//! revisits it.

use std::collections::BTreeSet;
use std::fs;

mod support;
use support::text::contains_whole_phrase;
use support::yaml_lite::{
    cargo_invocations, cargo_subcommands, command_lines, identifiers, key_values, nested_blocks,
    runs_command, shell_command_text, shell_words, strip_shell_comment, top_level_block,
    top_level_permissions, unpinned_reason, uses_references, workflow_events,
};
use support::{read_repo_file, repo_root};

const WORKFLOW: &str = ".github/workflows/ci.yml";
const WORKFLOWS_DIR: &str = ".github/workflows";
const LOCAL_ACTIONS_DIR: &str = ".github/actions";

/// The only events the workflow runs on. An allow-list: `pull_request_target`,
/// `workflow_run`, `issue_comment` and every other event run with more trust than a plain
/// pull request, or let somebody else start the run, and banning them one by one leaves
/// the next one out.
const ALLOWED_EVENTS: [&str; 2] = ["push", "pull_request"];

/// The cargo subcommands the workflow may run: the four gates of AC-8, nothing else.
const ALLOWED_CARGO_SUBCOMMANDS: [&str; 4] = ["fmt", "clippy", "build", "test"];

/// The subcommands that publish or authenticate (K3). They are named in the failure
/// message; anything outside `ALLOWED_CARGO_SUBCOMMANDS` is refused whether named or not.
const FORBIDDEN_CARGO_SUBCOMMANDS: [&str; 3] = ["publish", "login", "install"];

/// Cargo subcommands that resolve the dependency graph, and so rewrite a stale
/// Cargo.lock unless they are told not to.
const LOCK_RESOLVING_SUBCOMMANDS: [&str; 7] =
    ["bench", "build", "check", "clippy", "doc", "run", "test"];

/// Commands that would override or bypass the pinned toolchain.
const TOOLCHAIN_OVERRIDES: [&str; 6] = [
    "RUSTUP_TOOLCHAIN",
    "rustup default",
    "rustup override",
    "rustup toolchain install",
    "rustup update",
    "cargo +",
];

fn workflow() -> String {
    read_repo_file(WORKFLOW)
}

fn trigger_names() -> BTreeSet<String> {
    let block = top_level_block(&workflow(), "on")
        .unwrap_or_else(|| panic!("{WORKFLOW} must have a top-level `on:` key"));
    identifiers(&block)
}

fn has_token(line: &str, wanted: &[&str]) -> bool {
    line.split_whitespace().any(|token| wanted.contains(&token))
}

/// True when `line` runs `cargo <subcommand>` and hands `--locked` to cargo itself
/// (before any standalone `--`, which would send it to the compiler or test harness).
fn runs_locked(line: &str, subcommand: &str) -> bool {
    cargo_invocations(line)
        .iter()
        .any(|run| run.subcommand == subcommand && run.passes("--locked"))
}

/// True when `line` runs `cargo fmt` over the whole workspace in check mode: `--all` for
/// cargo, and `--check` for cargo or, after `--`, for rustfmt. A step `name:` that says so
/// runs nothing.
fn runs_fmt_check(line: &str) -> bool {
    cargo_invocations(line).iter().any(|run| {
        run.subcommand == "fmt"
            && run.passes("--all")
            && (run.passes("--check") || run.passthrough.iter().any(|word| word == "--check"))
    })
}

// ---------------------------------------------------------------------------
// The policies: workflow text in, problems out (empty means the policy holds).
// ---------------------------------------------------------------------------

/// The events of `on:` are exactly `ALLOWED_EVENTS`.
fn trigger_problems(text: &str) -> Vec<String> {
    match workflow_events(text) {
        Err(why) => vec![format!(
            "{WORKFLOW}: the `on:` events cannot be read ({why}); write them as a block \
             mapping, a flow sequence or a single event name"
        )],
        Ok(events) => {
            let expected: BTreeSet<String> = ALLOWED_EVENTS
                .iter()
                .map(|event| (*event).to_owned())
                .collect();
            if events == expected {
                Vec::new()
            } else {
                vec![format!(
                    "{WORKFLOW} must run on exactly {ALLOWED_EVENTS:?} and nothing else: any \
                     other event (workflow_run, issue_comment, workflow_dispatch, schedule, \
                     pull_request_target, ...) lets someone else start a run or gives it more \
                     trust; found {events:?}"
                )]
            }
        }
    }
}

/// The column-0 `permissions:` block is exactly `contents: read`.
fn permission_problems(text: &str) -> Vec<String> {
    match top_level_permissions(text) {
        Err(why) => vec![format!(
            "{WORKFLOW} must declare a top-level `permissions:` block with `contents: read` \
             ({why}); a block at job level does not cover the workflow"
        )],
        Ok(entries) => {
            let expected = vec![("contents".to_owned(), "read".to_owned())];
            if entries == expected {
                Vec::new()
            } else {
                vec![format!(
                    "the top-level `permissions:` block of {WORKFLOW} must be exactly \
                     `contents: read` and no other scope, found {entries:?}"
                )]
            }
        }
    }
}

/// Nothing publishes a crate or carries a registry credential (K3).
///
/// * The two plain substrings that were always refused stay refused, comments included.
/// * Every `cargo` that a `run:` command starts must name one of the four gates. The
///   subcommand is read past a `+toolchain` word and past flags, so `cargo +nightly
///   publish` and `cargo --locked publish` are seen for what they are.
/// * The word `publish` may not appear in any command.
/// * No `secrets` reference at all (`secrets.X`, `secrets['X']`, `secrets: inherit`), and
///   no `CARGO_REGISTR...` environment name (`CARGO_REGISTRY_TOKEN` and
///   `CARGO_REGISTRIES_<NAME>_TOKEN` alike). Comments are not searched for these two.
fn publish_problems(text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for forbidden in ["cargo publish", "CARGO_REGISTRY_TOKEN"] {
        if text.contains(forbidden) {
            problems.push(format!("{WORKFLOW} must not contain `{forbidden}`"));
        }
    }
    for line in command_lines(text) {
        for subcommand in cargo_subcommands(&line) {
            if FORBIDDEN_CARGO_SUBCOMMANDS.contains(&subcommand.as_str()) {
                problems.push(format!(
                    "`cargo {subcommand}` publishes or authenticates, which K3 forbids: {line}"
                ));
            } else if !ALLOWED_CARGO_SUBCOMMANDS.contains(&subcommand.as_str()) {
                problems.push(format!(
                    "`cargo {subcommand}` is not one of the gates {ALLOWED_CARGO_SUBCOMMANDS:?}: \
                     {line}"
                ));
            }
        }
        let publishes = shell_command_text(&line).is_some_and(|command| {
            shell_words(&command)
                .iter()
                .any(|word| word.eq_ignore_ascii_case("publish"))
        });
        if publishes {
            problems.push(format!("a command must not say `publish`: {line}"));
        }
    }
    for line in text.lines() {
        let code = strip_shell_comment(line).to_lowercase();
        if contains_whole_phrase(&code, "secrets") {
            problems.push(format!(
                "{WORKFLOW} must not use secrets (nothing in this workflow needs one): {}",
                line.trim()
            ));
        }
        if code.contains("cargo_registr") {
            problems.push(format!(
                "{WORKFLOW} must not set a cargo registry variable (K3): {}",
                line.trim()
            ));
        }
    }
    problems
}

/// The toolchain comes from rust-toolchain.toml through an explicit `rustup show` that a
/// `run:` command performs, and nothing overrides it.
fn toolchain_problems(text: &str) -> Vec<String> {
    let lines = command_lines(text);
    let mut problems = Vec::new();
    if !lines
        .iter()
        .any(|line| runs_command(line, "rustup", "show"))
    {
        problems.push(format!(
            "{WORKFLOW} must contain an explicit `rustup show` step, as a `run:` command (a \
             step `name:` that says so runs nothing)"
        ));
    }
    for line in &lines {
        for forbidden in TOOLCHAIN_OVERRIDES {
            if line.contains(forbidden) {
                problems.push(format!(
                    "`{forbidden}` would override the pinned toolchain: {line}"
                ));
            }
        }
        if line.trim_start_matches("- ").starts_with("toolchain:") {
            problems.push(format!(
                "a `toolchain:` input would override the pinned toolchain: {line}"
            ));
        }
    }
    problems
}

/// The same four gates as the acceptance criteria: fmt check, clippy with warnings denied
/// over all targets, build and test, each over the whole workspace, each as a `run:`
/// command. The clippy, build and test gates also pass `--locked` to cargo, so a
/// Cargo.lock that is out of date fails the run; without it cargo rewrites the lock and
/// carries on.
fn gate_problems(text: &str) -> Vec<String> {
    let lines = command_lines(text);
    let any = |predicate: &dyn Fn(&str) -> bool| lines.iter().any(|line| predicate(line));
    let mut problems = Vec::new();

    if !any(&runs_fmt_check) {
        problems.push(format!(
            "{WORKFLOW} must run `cargo fmt --all --check`, as a `run:` command (a step \
             `name:` that says so runs nothing)"
        ));
    }
    if !any(&|line| {
        line.contains("cargo clippy")
            && has_token(line, &["--workspace", "--all"])
            && has_token(line, &["--all-targets"])
            && (line.contains("-D warnings") || line.contains("-Dwarnings"))
            && runs_locked(line, "clippy")
    }) {
        problems.push(format!(
            "{WORKFLOW} must run `cargo clippy --workspace --all-targets --locked -- -D \
             warnings` (`--locked` goes before the `--`, where cargo reads it)"
        ));
    }
    if !any(&|line| {
        line.contains("cargo build")
            && has_token(line, &["--workspace", "--all"])
            && runs_locked(line, "build")
    }) {
        problems.push(format!(
            "{WORKFLOW} must run `cargo build --workspace --locked`"
        ));
    }
    if !any(&|line| {
        line.contains("cargo test")
            && has_token(line, &["--workspace", "--all"])
            && runs_locked(line, "test")
    }) {
        problems.push(format!(
            "{WORKFLOW} must run `cargo test --workspace --locked`"
        ));
    }
    problems
}

/// Every checkout fetches the whole history. The commit-message scan in `repo_hygiene.rs`
/// refuses to run on a shallow checkout, and GitHub's checkout action is shallow unless
/// `fetch-depth: 0` says otherwise.
fn history_problems(text: &str) -> Vec<String> {
    let checkouts = uses_references(text)
        .iter()
        .filter(|reference| reference.starts_with("actions/checkout@"))
        .count();
    let depths = key_values(text, "fetch-depth");
    if checkouts > 0 && depths.len() >= checkouts && depths.iter().all(|depth| depth == "0") {
        Vec::new()
    } else {
        vec![format!(
            "{WORKFLOW} must check the code out with `fetch-depth: 0` on every checkout step \
             ({checkouts} checkout step(s), `fetch-depth` values {depths:?}): the commit \
             footer scan reads every commit message and refuses to run on a shallow checkout"
        )]
    }
}

/// The `.github` layout: the workflow directory holds `ci.yml` and nothing else, there is
/// no local actions directory, and the workflow runs no local action from anywhere. A
/// second workflow file or a local composite action runs code that none of the checks in
/// this file reads.
fn layout_problems(
    workflow_entries: &[String],
    local_actions_dir_present: bool,
    local_references: &[String],
) -> Vec<String> {
    let mut problems = Vec::new();
    let names: Vec<&str> = workflow_entries.iter().map(String::as_str).collect();
    if names != ["ci.yml"] {
        problems.push(format!(
            "{WORKFLOWS_DIR}/ must hold exactly `ci.yml`, found {names:?}: every other file \
             there is a workflow that escapes the checks in this suite"
        ));
    }
    if local_actions_dir_present {
        problems.push(format!(
            "{LOCAL_ACTIONS_DIR}/ must not exist: a local composite action runs code that no \
             check here reads"
        ));
    }
    for reference in local_references {
        problems.push(format!(
            "`uses: {reference}` runs a local action; {WORKFLOW} may use pinned actions from \
             other repositories only"
        ));
    }
    problems
}

/// The names of the entries of `.github/workflows/`, sorted. A missing directory has none.
fn workflow_directory_entries() -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(repo_root().join(WORKFLOWS_DIR))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

// ---------------------------------------------------------------------------
// The checks of the real workflow file.
// ---------------------------------------------------------------------------

/// Given the workflow
/// When its triggers are read
/// Then it runs on push and on pull_request.
#[test]
fn workflow_triggers_on_push_and_pull_request() {
    let triggers = trigger_names();
    for needed in ["push", "pull_request"] {
        assert!(
            triggers.contains(needed),
            "{WORKFLOW} must trigger on `{needed}`, found {triggers:?}"
        );
    }
}

/// Given the workflow
/// When its triggers are read
/// Then it does not use `pull_request_target`, which would run with a privileged token
/// against code from forks.
#[test]
fn workflow_does_not_use_the_privileged_pull_request_target_trigger() {
    assert!(
        !trigger_names().contains("pull_request_target"),
        "{WORKFLOW} must not trigger on pull_request_target"
    );
}

/// Given the workflow
/// When the events under `on:` are listed
/// Then they are exactly `push` and `pull_request`. An allow-list: banning
/// `pull_request_target` alone left `workflow_run`, `issue_comment` and the rest open.
#[test]
fn workflow_triggers_are_exactly_push_and_pull_request() {
    let problems = trigger_problems(&workflow());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Given the workflow
/// When its jobs are read
/// Then every job runs on ubuntu-latest and sets a positive timeout-minutes.
#[test]
fn workflow_runs_on_ubuntu_latest_with_a_timeout() {
    let text = workflow();
    let runners = key_values(&text, "runs-on");
    let timeouts = key_values(&text, "timeout-minutes");
    assert!(!runners.is_empty(), "{WORKFLOW} must declare `runs-on`");
    assert!(
        runners.iter().all(|runner| runner == "ubuntu-latest"),
        "every job must run on ubuntu-latest, found {runners:?}"
    );
    assert!(
        timeouts.len() >= runners.len(),
        "every job must set `timeout-minutes` ({} jobs, {} timeouts)",
        runners.len(),
        timeouts.len()
    );
    for timeout in &timeouts {
        assert!(
            timeout.parse::<u32>().is_ok_and(|minutes| minutes > 0),
            "`timeout-minutes` must be a positive number, found `{timeout}`"
        );
    }
}

/// Given the workflow
/// When its permissions are read
/// Then the token is declared read-only (`contents: read`) and no permission block grants
/// any write access.
#[test]
fn workflow_token_is_read_only() {
    let blocks = nested_blocks(&workflow(), "permissions");
    assert!(
        blocks
            .iter()
            .any(|block| block.contains("contents: read") || block.contains("contents:read")),
        "{WORKFLOW} must declare `permissions` with `contents: read`, found {blocks:?}"
    );
    for block in &blocks {
        assert!(
            !block.contains("write"),
            "no permission block may grant write access, found `{block}`"
        );
    }
}

/// Given the workflow
/// When its column-0 `permissions:` block is read
/// Then it exists and holds `contents: read` and no other scope. The test above is
/// satisfied by a block at job level alone, which leaves the rest of the workflow on the
/// repository's default token.
#[test]
fn workflow_declares_exactly_contents_read_at_the_top_level() {
    let problems = permission_problems(&workflow());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Given the workflow
/// When every `uses:` reference is read
/// Then each one is pinned to a full 40-digit commit SHA (local actions excepted).
#[test]
fn every_action_is_pinned_to_a_full_commit_sha() {
    let references = uses_references(&workflow());
    assert!(
        !references.is_empty(),
        "{WORKFLOW} must check the code out with an action, so there is something to pin"
    );
    let problems: Vec<String> = references
        .iter()
        .filter_map(|reference| {
            unpinned_reason(reference).map(|reason| format!("`{reference}`: {reason}"))
        })
        .collect();
    assert!(
        problems.is_empty(),
        "every action must be pinned to a full commit SHA:\n{}",
        problems.join("\n")
    );
}

/// Given the workflow
/// When its commands are read
/// Then the toolchain comes from rust-toolchain.toml through an explicit `rustup show`
/// `run:` command, and nothing overrides it.
#[test]
fn workflow_gets_its_toolchain_from_rust_toolchain_toml() {
    let problems = toolchain_problems(&workflow());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Given the workflow
/// When its commands are read
/// Then it runs the same four gates as the acceptance criteria: fmt check, clippy with
/// warnings denied over all targets, build and test, each over the whole workspace, each
/// as a `run:` command. The clippy, build and test gates also pass `--locked` to cargo, so
/// a Cargo.lock that is out of date fails the run; without it cargo rewrites the lock and
/// carries on.
#[test]
fn workflow_runs_fmt_clippy_build_and_test() {
    let problems = gate_problems(&workflow());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Given the workflow
/// When every `cargo` command that resolves dependencies is read
/// Then each one passes `--locked` to cargo itself, and the three gates the workflow
/// exists for (clippy, build and test) each run at least once. One unlocked command is
/// enough to rewrite a stale Cargo.lock for every command after it, so a single locked
/// gate would prove nothing.
#[test]
fn every_dependency_resolving_cargo_command_passes_locked() {
    let runs: Vec<_> = command_lines(&workflow())
        .iter()
        .flat_map(|line| cargo_invocations(line))
        .collect();
    for gate in ["clippy", "build", "test"] {
        assert!(
            runs.iter().any(|run| run.subcommand == gate),
            "{WORKFLOW} must run `cargo {gate}`"
        );
    }
    let unlocked: Vec<String> = runs
        .iter()
        .filter(|run| LOCK_RESOLVING_SUBCOMMANDS.contains(&run.subcommand.as_str()))
        .filter(|run| !run.passes("--locked"))
        .map(|run| {
            let after_separator = run.passthrough.iter().any(|word| word == "--locked");
            format!(
                "`cargo {} {}`{}",
                run.subcommand,
                run.cargo_args.join(" "),
                if after_separator {
                    " (its `--locked` comes after `--` and never reaches cargo)"
                } else {
                    ""
                }
            )
        })
        .collect();
    assert!(
        unlocked.is_empty(),
        "every cargo command that resolves dependencies must pass `--locked`, but these do not:\n{}",
        unlocked.join("\n")
    );
}

/// Given the workflow
/// When its commands, variables and expressions are read
/// Then nothing publishes a crate or carries a registry credential (K3): every `cargo`
/// names one of fmt, clippy, build and test, however a `+toolchain` or a flag is placed in
/// front of the subcommand; no command says `publish`; no `secrets` and no
/// `CARGO_REGISTR...` variable appears.
#[test]
fn workflow_does_not_publish_or_use_registry_credentials() {
    let problems = publish_problems(&workflow());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Given the workflow
/// When its checkout steps are read
/// Then each fetches the whole history (`fetch-depth: 0`), which the footer scan in
/// `repo_hygiene.rs` needs and checks for.
#[test]
fn workflow_checks_out_the_full_history() {
    let problems = history_problems(&workflow());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Given the `.github` directory
/// When it is listed
/// Then `.github/workflows/` holds exactly `ci.yml`, there is no `.github/actions/`, and
/// the workflow uses no local action. Each of those is a way to run code that none of the
/// checks in this file reads.
#[test]
fn github_directory_holds_the_one_workflow_and_no_local_actions() {
    let local_references: Vec<String> = uses_references(&workflow())
        .into_iter()
        .filter(|reference| reference.starts_with("./"))
        .collect();
    let problems = layout_problems(
        &workflow_directory_entries(),
        fs::symlink_metadata(repo_root().join(LOCAL_ACTIONS_DIR)).is_ok(),
        &local_references,
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

// ---------------------------------------------------------------------------
// The policies above, exercised on synthetic workflows. The first test shows that the
// base workflow satisfies every policy, so a refusal below can only come from the one
// change that the test makes to it.
// ---------------------------------------------------------------------------

mod policy_selftests {
    use super::*;

    /// A workflow that satisfies every policy in this file. Its SHA is made up.
    const GOOD: &str = "\
name: ci
on:
  push:
    branches: [main]
  pull_request:
permissions:
  contents: read
jobs:
  check:
    runs-on: ubuntu-latest
    timeout-minutes: 15
    steps:
      - uses: actions/checkout@0123456789abcdef0123456789abcdef01234567 # v4
        with:
          fetch-depth: 0
      - run: rustup show
      - run: cargo fmt --all --check
      - run: cargo clippy --workspace --all-targets --locked -- -D warnings
      - run: cargo build --workspace --locked
      - run: cargo test --workspace --locked
";

    /// `GOOD` with `from` replaced by `to`. A change that matches nothing is a mistake in
    /// the test, not a pass.
    fn changed(from: &str, to: &str) -> String {
        assert!(GOOD.contains(from), "the base workflow has no `{from}`");
        GOOD.replace(from, to)
    }

    /// `GOOD` with one more step: a `run:` command.
    fn with_run(command: &str) -> String {
        format!("{GOOD}      - run: {command}\n")
    }

    /// Every problem that any policy reports for `text`, tagged with the policy.
    fn all_problems(text: &str) -> Vec<String> {
        let mut problems = Vec::new();
        for (policy, found) in [
            ("triggers", trigger_problems(text)),
            ("permissions", permission_problems(text)),
            ("publish", publish_problems(text)),
            ("toolchain", toolchain_problems(text)),
            ("gates", gate_problems(text)),
            ("history", history_problems(text)),
            (
                "layout",
                layout_problems(
                    &["ci.yml".to_owned()],
                    false,
                    &uses_references(text)
                        .into_iter()
                        .filter(|reference| reference.starts_with("./"))
                        .collect::<Vec<_>>(),
                ),
            ),
        ] {
            problems.extend(
                found
                    .into_iter()
                    .map(|problem| format!("{policy}: {problem}")),
            );
        }
        problems
    }

    /// Given the base workflow
    /// When every policy judges it
    /// Then none reports a problem: the refusals in the other tests are caused by their
    /// own change and by nothing else.
    #[test]
    fn the_base_workflow_satisfies_every_policy() {
        let problems = all_problems(GOOD);
        assert!(problems.is_empty(), "{problems:#?}");
    }

    // --- triggers -----------------------------------------------------------

    /// Given a privileged or foreign event next to push and pull_request
    /// When the events are judged
    /// Then it is refused. Only `pull_request_target` was refused before.
    #[test]
    fn an_event_beyond_push_and_pull_request_is_refused() {
        for extra in [
            "workflow_run",
            "issue_comment",
            "pull_request_target",
            "workflow_dispatch",
            "schedule",
            "release",
            "repository_dispatch",
        ] {
            let text = changed(
                "  pull_request:\n",
                &format!("  pull_request:\n  {extra}:\n"),
            );
            assert!(
                !trigger_problems(&text).is_empty(),
                "`{extra}` must be refused"
            );
        }
    }

    /// Given the allowed events written in every form YAML offers
    /// When they are read
    /// Then the same two events come out, and a missing or extra one is refused.
    #[test]
    fn the_events_are_read_in_every_yaml_form() {
        let on = "on:\n  push:\n    branches: [main]\n  pull_request:\n";
        for (form, replacement, accepted) in [
            ("a block mapping", on, true),
            (
                "a block sequence",
                "on:\n  - push\n  - pull_request\n",
                true,
            ),
            ("a flow sequence", "on: [push, pull_request]\n", true),
            (
                "a quoted flow sequence",
                "on: ['push', \"pull_request\"]\n",
                true,
            ),
            (
                "a flow mapping",
                "on: {push: {branches: [main]}, pull_request: {}}\n",
                true,
            ),
            ("push alone", "on: [push]\n", false),
            ("a single event name", "on: push\n", false),
            (
                "one more event",
                "on: [push, pull_request, workflow_run]\n",
                false,
            ),
            (
                "a block sequence with one more",
                "on:\n  - push\n  - pull_request\n  - workflow_run\n",
                false,
            ),
            ("an empty on", "on:\n", false),
        ] {
            let text = changed(on, replacement);
            assert_eq!(
                trigger_problems(&text).is_empty(),
                accepted,
                "{form}: {:?}",
                trigger_problems(&text)
            );
        }
    }

    // --- permissions --------------------------------------------------------

    /// Given a workflow whose only `contents: read` sits at job level
    /// When the permissions are judged
    /// Then it is refused. `workflow_token_is_read_only` is satisfied by that alone, so the
    /// top level has to be checked on its own.
    #[test]
    fn contents_read_at_job_level_alone_is_refused() {
        let text = changed(
            "permissions:\n  contents: read\njobs:\n  check:\n",
            "jobs:\n  check:\n    permissions:\n      contents: read\n",
        );
        assert!(!permission_problems(&text).is_empty());
        let blocks = nested_blocks(&text, "permissions");
        assert!(
            blocks.iter().any(|block| block.contains("contents: read")),
            "the job-level block is what the older, any-depth check accepts: {blocks:?}"
        );
    }

    /// Given a top-level block with another scope, a write, a shorthand or nothing
    /// When the permissions are judged
    /// Then each is refused, and the inline flow form of the exact block is accepted.
    #[test]
    fn the_top_level_permissions_are_exactly_contents_read() {
        let block = "permissions:\n  contents: read\n";
        for (form, replacement, accepted) in [
            ("the exact block", block, true),
            (
                "the exact block inline",
                "permissions: { contents: read }\n",
                true,
            ),
            (
                "an extra read scope",
                "permissions:\n  contents: read\n  pull-requests: read\n",
                false,
            ),
            (
                "an extra write scope",
                "permissions:\n  contents: read\n  pull-requests: write\n",
                false,
            ),
            ("contents write", "permissions:\n  contents: write\n", false),
            ("read-all", "permissions: read-all\n", false),
            ("write-all", "permissions: write-all\n", false),
            ("an empty mapping", "permissions: {}\n", false),
            (
                "another scope only",
                "permissions:\n  actions: read\n",
                false,
            ),
        ] {
            let text = changed(block, replacement);
            assert_eq!(
                permission_problems(&text).is_empty(),
                accepted,
                "{form}: {:?}",
                permission_problems(&text)
            );
        }
        let without = changed("permissions:\n  contents: read\n", "");
        assert!(
            !permission_problems(&without).is_empty(),
            "no top-level block at all"
        );
    }

    // --- publishing and registry credentials --------------------------------

    /// Given a publish or another registry command, spelled every way the older substring
    /// check missed
    /// When the workflow is judged
    /// Then each is refused.
    #[test]
    fn every_spelling_of_a_publish_or_registry_command_is_refused() {
        for command in [
            "cargo publish",
            "cargo +nightly publish",
            "cargo --locked publish",
            "cargo -q publish --dry-run",
            "cargo   publish",
            "/usr/bin/cargo publish",
            "echo $(cargo publish)",
            "echo `cargo publish`",
            "bash -c \"cargo publish\"",
            "cargo build && cargo publish",
            "true || cargo publish",
            "cargo login",
            "cargo install ripgrep",
            "cargo yank --version 0.0.0",
            "cargo owner --add someone",
            "cargo workspaces publish",
            "cargo-publish",
        ] {
            let text = with_run(command);
            let problems = publish_problems(&text);
            assert!(!problems.is_empty(), "`{command}` must be refused");
        }
    }

    /// Given registry variables and secrets, spelled every way the older substring check
    /// missed
    /// When the workflow is judged
    /// Then each is refused.
    #[test]
    fn registry_variables_and_secrets_are_refused_however_they_are_spelled() {
        for (what, text) in [
            (
                "the named-registry token variable",
                changed(
                    "jobs:\n",
                    "env:\n  CARGO_REGISTRIES_CRATES_IO_TOKEN: x\njobs:\n",
                ),
            ),
            (
                "the default-registry token variable",
                changed("jobs:\n", "env:\n  CARGO_REGISTRY_TOKEN: x\njobs:\n"),
            ),
            (
                "another registry variable",
                changed("jobs:\n", "env:\n  CARGO_REGISTRY_DEFAULT: x\njobs:\n"),
            ),
            (
                "a lower-case registry variable",
                changed("jobs:\n", "env:\n  cargo_registries_x_index: x\njobs:\n"),
            ),
            (
                "a secret in an expression",
                with_run("echo ${{ secrets.CARGO_TOKEN }}"),
            ),
            (
                "a secret looked up by index",
                changed(
                    "jobs:\n",
                    "env:\n  TOKEN: ${{ secrets['CARGO_TOKEN'] }}\njobs:\n",
                ),
            ),
            (
                "the default token as a secret",
                changed(
                    "jobs:\n",
                    "env:\n  TOKEN: ${{ secrets.GITHUB_TOKEN }}\njobs:\n",
                ),
            ),
            (
                "inherited secrets",
                changed("jobs:\n", "jobs:\n  other:\n    secrets: inherit\n"),
            ),
        ] {
            assert!(
                !publish_problems(&text).is_empty(),
                "{what} must be refused"
            );
        }
    }

    /// Given harmless uses of toolchain words, flags and the word `secrets` in a comment
    /// When the workflow is judged
    /// Then they are accepted: the allow-list reads past `+toolchain` and flags, and a
    /// comment is not a reference.
    #[test]
    fn the_four_gates_with_a_toolchain_or_flags_and_a_comment_about_secrets_are_accepted() {
        for command in [
            "cargo +nightly fmt --all --check",
            "cargo --locked build --workspace",
            "cargo -q test --workspace --locked",
            "cargo clippy --workspace --all-targets --locked -- -D warnings",
            "cargo --version",
        ] {
            let text = with_run(command);
            let problems = publish_problems(&text);
            assert!(problems.is_empty(), "`{command}`: {problems:?}");
        }
        let commented = changed("jobs:\n", "# this workflow uses no secrets\njobs:\n");
        assert!(
            publish_problems(&commented).is_empty(),
            "{:?}",
            publish_problems(&commented)
        );
        let trailing = changed(
            "      - run: rustup show\n",
            "      - run: rustup show # no secrets involved\n",
        );
        assert!(
            publish_problems(&trailing).is_empty(),
            "{:?}",
            publish_problems(&trailing)
        );
    }

    // --- the toolchain step and the gates: `run:` lines only ----------------

    /// Given a workflow where `rustup show` is the NAME of a step and no command runs it
    /// When the toolchain policy judges it
    /// Then it is refused. A `name:` line used to satisfy the check.
    #[test]
    fn rustup_show_as_a_step_name_only_is_refused() {
        let text = changed("      - run: rustup show\n", "      - name: rustup show\n");
        assert!(
            toolchain_problems(&text)
                .iter()
                .any(|problem| problem.contains("rustup show")),
            "{:?}",
            toolchain_problems(&text)
        );
        let named_and_run = changed(
            "      - run: rustup show\n",
            "      - name: rustup show\n        run: rustup show\n",
        );
        assert!(toolchain_problems(&named_and_run).is_empty());
        let in_a_block = changed(
            "      - run: rustup show\n",
            "      - run: |\n          echo hello\n          rustup show\n",
        );
        assert!(toolchain_problems(&in_a_block).is_empty());
    }

    /// Given a workflow where `cargo fmt --all --check` is the NAME of a step and no
    /// command runs it
    /// When the gate policy judges it
    /// Then it is refused, while a real `run:` command, alone or in a block, is accepted.
    #[test]
    fn cargo_fmt_as_a_step_name_only_is_refused() {
        let text = changed(
            "      - run: cargo fmt --all --check\n",
            "      - name: cargo fmt --all --check\n",
        );
        assert!(
            gate_problems(&text)
                .iter()
                .any(|problem| problem.contains("cargo fmt")),
            "{:?}",
            gate_problems(&text)
        );
        let named_and_run = changed(
            "      - run: cargo fmt --all --check\n",
            "      - name: cargo fmt --all --check\n        run: cargo fmt --all --check\n",
        );
        assert!(gate_problems(&named_and_run).is_empty());
        let in_a_block = changed(
            "      - run: cargo fmt --all --check\n",
            "      - run: |\n          cargo fmt --all --check\n",
        );
        assert!(gate_problems(&in_a_block).is_empty());
    }

    /// Given both lines turned into step names at once
    /// When every policy judges the workflow
    /// Then both missing commands are reported.
    #[test]
    fn both_as_step_names_only_are_both_reported() {
        let text = changed("      - run: rustup show\n", "      - name: rustup show\n").replace(
            "      - run: cargo fmt --all --check\n",
            "      - name: cargo fmt --all --check\n",
        );
        assert!(!toolchain_problems(&text).is_empty());
        assert!(!gate_problems(&text).is_empty());
    }

    /// Given fmt commands that do not check the whole workspace
    /// When the gate policy judges them
    /// Then each is refused, and the form that hands `--check` to rustfmt is accepted.
    #[test]
    fn fmt_must_check_the_whole_workspace() {
        for (command, accepted) in [
            ("cargo fmt --all --check", true),
            ("cargo fmt --all -- --check", true),
            ("cargo +nightly fmt --check --all", true),
            ("cargo fmt --check", false),
            ("cargo fmt --all", false),
            ("cargo fmt -- --check --all", false),
        ] {
            let text = changed("cargo fmt --all --check", command);
            assert_eq!(
                gate_problems(&text).is_empty(),
                accepted,
                "`{command}`: {:?}",
                gate_problems(&text)
            );
        }
    }

    // --- the full history for the footer scan -------------------------------

    /// Given a checkout without `fetch-depth: 0`, or with another depth
    /// When the history policy judges it
    /// Then it is refused: the footer scan would stop at the one commit that was fetched.
    #[test]
    fn a_checkout_that_is_not_told_to_fetch_everything_is_refused() {
        let without = changed("        with:\n          fetch-depth: 0\n", "");
        assert!(!history_problems(&without).is_empty());
        let shallow = changed("fetch-depth: 0", "fetch-depth: 1");
        assert!(!history_problems(&shallow).is_empty());
        let none = changed(
            "      - uses: actions/checkout@0123456789abcdef0123456789abcdef01234567 # v4\n        with:\n          fetch-depth: 0\n",
            "",
        );
        assert!(
            !history_problems(&none).is_empty(),
            "no checkout at all proves nothing"
        );
    }

    // --- the layout of `.github` --------------------------------------------

    fn entries(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    /// Given a `.github` layout with a second workflow, a local actions directory, a
    /// renamed or missing workflow, or a workflow that runs a local action
    /// When the layout is judged
    /// Then each is refused, and the one-workflow layout is accepted.
    #[test]
    fn a_second_workflow_a_local_action_or_a_missing_workflow_is_refused() {
        assert!(layout_problems(&entries(&["ci.yml"]), false, &[]).is_empty());
        for (what, names, actions_dir, references) in [
            (
                "a second workflow file",
                entries(&["ci.yml", "release.yml"]),
                false,
                vec![],
            ),
            (
                "a workflow file in another extension",
                entries(&["ci.yml", "extra.yaml"]),
                false,
                vec![],
            ),
            (
                "a hidden file",
                entries(&["ci.yml", ".hidden.yml"]),
                false,
                vec![],
            ),
            (
                "a nested directory",
                entries(&["ci.yml", "more"]),
                false,
                vec![],
            ),
            ("no workflow", entries(&[]), false, vec![]),
            ("another name", entries(&["ci.yaml"]), false, vec![]),
            (
                "a local actions directory",
                entries(&["ci.yml"]),
                true,
                vec![],
            ),
            (
                "a local action next to the workflows",
                entries(&["ci.yml"]),
                false,
                vec!["./.github/actions/setup".to_owned()],
            ),
            (
                "a local action anywhere else",
                entries(&["ci.yml"]),
                false,
                vec!["./tools/ci-action".to_owned()],
            ),
        ] {
            assert!(
                !layout_problems(&names, actions_dir, &references).is_empty(),
                "{what} must be refused"
            );
        }
    }

    /// Given a workflow that runs a local action
    /// When the policies judge it
    /// Then the layout policy refuses it, though the older pin check lets local actions
    /// through.
    #[test]
    fn a_workflow_that_uses_a_local_action_is_refused_although_it_is_pinned() {
        let text =
            with_run("true").replace("      - run: true\n", "      - uses: ./tools/ci-action\n");
        assert!(
            uses_references(&text)
                .iter()
                .all(|reference| unpinned_reason(reference).is_none()),
            "the pin check accepts a local action"
        );
        assert!(
            all_problems(&text)
                .iter()
                .any(|problem| problem.starts_with("layout:")),
            "{:?}",
            all_problems(&text)
        );
    }
}
