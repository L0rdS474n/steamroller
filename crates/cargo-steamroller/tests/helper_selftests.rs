//! Self-tests for the helpers in `support`.
//!
//! The contract suites lean on a few small readers (TOML, workflow YAML, phrase
//! matching). These tests pin the readers' behaviour on synthetic input, so a wrong
//! helper can never be mistaken for a wrong deliverable. All inputs are made up here.

mod support;
use support::lock_graph::{
    dependent_problems, edge_table_problems, forbidden_reach_problems, leaf_problems,
    missing_packages, LockGraph,
};
use support::text::{
    bare_all_claims, contains_whole_phrase, fenced_code_blocks, first_match, first_whole_phrase,
    indented_code_blocks, inline_code_spans, missing_banner_phrases, negation_form, phrase_form,
    strip_ansi, words,
};
use support::toml_lite::{
    declares_package_key, package_value, parse_string_array, unquote, Toml, Value,
};
use support::yaml_lite::{
    cargo_invocations, cargo_subcommands, command_lines, identifiers, key_values, nested_blocks,
    runs_command, shell_command_text, top_level_block, top_level_permissions, unpinned_reason,
    uses_references, workflow_events,
};
use support::{code_lines, is_dated_nightly_channel, is_nightly_channel, lockstep_problem};

const SAMPLE_SHA: &str = "0123456789abcdef0123456789abcdef01234567";

const FACADE: &str = "steamroller";
const MACROS: &str = "steamroller-macros";
const TOOL: &str = "cargo-steamroller";
const WORKSPACE: [&str; 3] = [FACADE, MACROS, TOOL];

// ---------------------------------------------------------------------------
// TOML reader
// ---------------------------------------------------------------------------

#[test]
fn toml_reader_handles_comments_strings_arrays_and_headers() {
    let toml = Toml::parse(
        r##"
# leading comment
[workspace]
members = [
    "crates/a", # first
    "crates/b",
]
resolver = "2"

[package]
name = "has#hash" # trailing comment
license.workspace = true

[[bin]]
name = "one"

[[bin]]
name = "two"
"##,
    );
    assert_eq!(toml.raw("workspace", "resolver"), Some("\"2\""));
    assert_eq!(
        parse_string_array(toml.raw("workspace", "members").expect("members")),
        Some(vec!["crates/a".to_owned(), "crates/b".to_owned()])
    );
    assert_eq!(
        toml.raw("package", "name").and_then(unquote).as_deref(),
        Some("has#hash")
    );
    assert_eq!(toml.raw("package", "license.workspace"), Some("true"));
    let bins: Vec<String> = toml
        .tables_named("bin")
        .filter_map(|table| table.get("name").and_then(unquote))
        .collect();
    assert_eq!(bins, ["one", "two"]);
    assert!(toml.has_table("workspace") && !toml.has_table("dependencies"));
}

#[test]
fn string_array_reader_accepts_plain_string_arrays_only() {
    assert_eq!(
        parse_string_array("[\"a\", 'b',]"),
        Some(vec!["a".to_owned(), "b".to_owned()])
    );
    assert_eq!(parse_string_array("[]"), Some(Vec::new()));
    assert_eq!(parse_string_array("[1, 2]"), None);
    assert_eq!(parse_string_array("\"a\""), None);
}

#[test]
fn package_values_follow_workspace_inheritance() {
    let workspace = Toml::parse(
        "[workspace.package]\nlicense = \"WTFPL\"\npublish = false\nedition = \"2021\"\n",
    );
    let dotted = Toml::parse("[package]\nname = \"a\"\nlicense.workspace = true\n");
    let inline = Toml::parse("[package]\nname = \"a\"\nlicense = { workspace = true }\n");
    let direct = Toml::parse("[package]\nname = \"a\"\nlicense = \"MIT\"\n");
    let absent = Toml::parse("[package]\nname = \"a\"\n");
    let flag = Toml::parse("[package]\nname = \"a\"\npublish = false\n");
    let wtfpl = Value::Str("WTFPL".to_owned());

    assert_eq!(package_value(&dotted, &workspace, "license"), wtfpl);
    assert_eq!(package_value(&inline, &workspace, "license"), wtfpl);
    assert_eq!(
        package_value(&direct, &workspace, "license"),
        Value::Str("MIT".to_owned())
    );
    assert_eq!(package_value(&absent, &workspace, "license"), Value::Absent);
    assert_eq!(
        package_value(&flag, &workspace, "publish"),
        Value::Bool(false)
    );

    assert!(declares_package_key(&dotted, &workspace, "license"));
    assert!(declares_package_key(&absent, &workspace, "edition"));
    assert!(!declares_package_key(&absent, &workspace, "authors"));
}

#[test]
fn nightly_channel_check_accepts_only_nightly_forms() {
    for accepted in ["nightly", "nightly-2026-12-11", "nightly-2027-01-31"] {
        assert!(is_nightly_channel(accepted), "{accepted} must be accepted");
    }
    for rejected in [
        "stable",
        "beta",
        "1.102.0",
        "Nightly",
        "nightly-",
        "nightly-2026-13-01",
        "nightly-2026-12-32",
        "nightly-2026-00-10",
        "nightly-26-12-11",
        "nightly-2026-1-11",
        "nightly-2026-12-11-extra",
    ] {
        assert!(!is_nightly_channel(rejected), "{rejected} must be rejected");
    }
}

#[test]
fn toolchain_pin_check_accepts_only_dated_nightlies_with_real_calendar_dates() {
    for accepted in [
        "nightly-2026-12-12",
        "nightly-2027-01-31",
        "nightly-2026-06-30",
        "nightly-2028-02-29",
        "nightly-2000-02-29",
    ] {
        assert!(
            is_dated_nightly_channel(accepted),
            "{accepted} must be accepted"
        );
    }
    for rejected in [
        // The floating channel is the case this check exists for.
        "nightly",
        "stable",
        "beta",
        "1.102.0",
        "Nightly-2026-12-12",
        "nightly-",
        // Dates that are shaped right but are not days of the calendar.
        "nightly-2026-02-29",
        "nightly-2100-02-29",
        "nightly-2026-04-31",
        "nightly-2026-06-31",
        "nightly-2026-13-01",
        "nightly-2026-12-32",
        "nightly-2026-00-10",
        "nightly-2026-12-00",
        // Shapes other than YYYY-MM-DD.
        "nightly-26-12-11",
        "nightly-2026-1-11",
        "nightly-2026-12-11-extra",
        "nightly-2026/12/11",
        "nightly-+026-12-11",
        "nightly-2026-12-11 ",
        " nightly-2026-12-12",
    ] {
        assert!(
            !is_dated_nightly_channel(rejected),
            "{rejected:?} must be rejected"
        );
    }
    assert!(
        is_nightly_channel("nightly") && !is_dated_nightly_channel("nightly"),
        "the pin check must be stricter than the general nightly check"
    );
}

#[test]
fn version_lockstep_check_demands_one_shared_semantic_version() {
    let versions = |values: &[Value]| -> Vec<(String, Value)> {
        values
            .iter()
            .enumerate()
            .map(|(index, value)| (format!("member-{index}"), value.clone()))
            .collect()
    };
    let text = |version: &str| Value::Str(version.to_owned());

    for shared in ["0.0.0", "1.2.3", "0.1.0-alpha.1", "2.0.0+build.5"] {
        assert_eq!(
            lockstep_problem(&versions(&[text(shared), text(shared), text(shared)])),
            None,
            "three packages at {shared} are in lockstep"
        );
    }

    let drifted = lockstep_problem(&versions(&[text("0.0.0"), text("0.0.1"), text("0.0.0")]))
        .expect("a package at another version is a problem");
    assert!(
        drifted.contains("member-0 = 0.0.0") && drifted.contains("member-1 = 0.0.1"),
        "the problem must name the versions it found: {drifted}"
    );

    // An absent version must not count as "equal to the others", not even when all are
    // absent: that would let a manifest without versions pass.
    for broken in [
        vec![Value::Absent, Value::Absent, Value::Absent],
        vec![text("0.0.0"), Value::Absent, text("0.0.0")],
        vec![text("0.0.0"), Value::Bool(true), text("0.0.0")],
        vec![text("0.0.0"), Value::Raw("{ workspace = true }".to_owned())],
        vec![text("latest"), text("latest")],
        vec![text("0.1"), text("0.1")],
        vec![text(""), text("")],
    ] {
        assert!(
            lockstep_problem(&versions(&broken)).is_some(),
            "must report a problem for {broken:?}"
        );
    }
    assert!(
        lockstep_problem(&[]).is_some(),
        "nothing to compare is not lockstep"
    );

    // Through the manifest reader: inherited and written-out versions are one value, a
    // drifted literal is not.
    let workspace = Toml::parse("[workspace.package]\nversion = \"0.0.0\"\n");
    let inherited = Toml::parse("[package]\nname = \"a\"\nversion.workspace = true\n");
    let same = Toml::parse("[package]\nname = \"b\"\nversion = \"0.0.0\"\n");
    let drifted_manifest = Toml::parse("[package]\nname = \"c\"\nversion = \"0.0.1\"\n");
    let resolve = |manifests: &[&Toml]| -> Vec<(String, Value)> {
        manifests
            .iter()
            .enumerate()
            .map(|(index, manifest)| {
                (
                    format!("manifest-{index}"),
                    package_value(manifest, &workspace, "version"),
                )
            })
            .collect()
    };
    assert_eq!(lockstep_problem(&resolve(&[&inherited, &same])), None);
    assert!(lockstep_problem(&resolve(&[&inherited, &same, &drifted_manifest])).is_some());
}

// ---------------------------------------------------------------------------
// Text helpers
// ---------------------------------------------------------------------------

#[test]
fn phrase_form_ignores_colour_case_apostrophes_and_wrapping() {
    assert_eq!(strip_ansi("\u{1b}[1mdid\u{1b}[0m NOT"), "did NOT");
    assert_eq!(
        phrase_form("I Did\n   NOT  \u{1b}[31msteamroll\u{1b}[0m \u{2013} I didn\u{2019}t"),
        "i did not steamroll \u{2013} i didn't"
    );
    assert_eq!(first_match("a b c", &["x", "b", "c"]), Some("b"));
    assert_eq!(first_match("a b c", &["x", "y"]), None);
}

#[test]
fn bare_all_detector_flags_claims_and_spares_mentions_and_other_words() {
    for claim in [
        "catches ALL problems",
        "ALL good",
        "(ALL)",
        "it works ALL the time\nreally",
    ] {
        assert_eq!(bare_all_claims(claim).len(), 1, "must flag: {claim}");
    }
    for fine in [
        "all of it",
        "INSTALL it",
        "ALLOW this",
        "never a bare \"ALL\"",
        "never a bare `ALL`",
        "never a bare \u{201c}ALL\u{201d}",
        "",
    ] {
        assert!(bare_all_claims(fine).is_empty(), "must spare: {fine}");
    }
}

#[test]
fn words_are_lower_case_runs_of_letters_digits_and_apostrophes() {
    assert_eq!(
        words("Don\u{2019}t PANIC, it's CI!"),
        ["don't", "panic", "it's", "ci"]
    );
}

#[test]
fn fenced_code_blocks_are_extracted_even_when_unclosed() {
    let markdown = "text\n```sh\ncargo build\n```\nmore\n~~~\nsecond\n~~~\n```\nunclosed";
    assert_eq!(
        fenced_code_blocks(markdown),
        ["cargo build", "second", "unclosed"]
    );
}

#[test]
fn whole_phrase_matching_does_not_look_inside_longer_words() {
    for (haystack, needle) in [
        ("it changed nothing at all", "changed nothing"),
        ("changed nothing", "changed nothing"),
        ("(changed nothing)", "changed nothing"),
        ("a joke-ware crate", "joke"),
        ("exchanged nothing, changed nothing", "changed nothing"),
    ] {
        assert!(
            contains_whole_phrase(haystack, needle),
            "`{needle}` is a whole phrase of `{haystack}`"
        );
    }
    for (haystack, needle) in [
        ("it exchanged nothing", "changed nothing"),
        ("changed nothings", "changed nothing"),
        ("you cannot for production", "not for production"),
        ("jokes", "joke"),
        ("anything", ""),
    ] {
        assert!(
            !contains_whole_phrase(haystack, needle),
            "`{needle}` is no whole phrase of `{haystack}`"
        );
    }
    assert_eq!(first_whole_phrase("a b c", &["x", "b", "c"]), Some("b"));
    assert_eq!(first_whole_phrase("abc", &["b"]), None);
}

#[test]
fn negation_form_spells_contractions_out() {
    assert_eq!(
        negation_form("It DIDN'T touch; it isn\u{2019}t done"),
        "it did not touch; it is not done"
    );
    assert_eq!(
        negation_form("We won't, they can't, you don't"),
        "we will not, they cannot, you do not"
    );
    assert_eq!(negation_form("Plain text stays."), "plain text stays.");
}

#[test]
fn banner_check_needs_the_joke_and_not_for_production_and_names_what_is_missing() {
    assert!(missing_banner_phrases("A JOKE.\nNot for\nproduction!").is_empty());
    assert_eq!(missing_banner_phrases("A joke."), ["not for production"]);
    assert_eq!(missing_banner_phrases("Not for production."), ["joke"]);
    assert_eq!(
        missing_banner_phrases("Production-ready, and also a joke."),
        ["not for production"]
    );
    assert_eq!(
        missing_banner_phrases("Cannot for production, jokes aside."),
        ["joke", "not for production"]
    );
}

#[test]
fn inline_code_spans_follow_the_markdown_rules_that_matter_here() {
    assert_eq!(inline_code_spans("Use `cargo test` now."), ["cargo test"]);
    assert_eq!(inline_code_spans("Two: `a` and `b`."), ["a", "b"]);
    assert_eq!(inline_code_spans("Double ``a ` b`` run."), ["a ` b"]);
    assert_eq!(inline_code_spans("Across `a\nb` lines."), ["a b"]);
    assert!(inline_code_spans("A stray ` backtick.").is_empty());
    assert!(
        inline_code_spans("One `open\n\nclosed` later.").is_empty(),
        "a blank line ends the paragraph, so the span never closes"
    );
    assert!(
        inline_code_spans("```sh\n`not a span`\n```\n").is_empty(),
        "fenced code is not searched for spans"
    );
    assert_eq!(inline_code_spans("```sh\nx\n```\nThen `y`.\n"), ["y"]);
}

#[test]
fn indented_code_blocks_are_runs_of_indented_lines_outside_fences() {
    assert_eq!(
        indented_code_blocks("Text:\n\n    one\n    two\n\nMore text.\n"),
        ["one\ntwo"]
    );
    assert_eq!(
        indented_code_blocks("Text:\n\n\tone\n\n    two\n"),
        ["one\ntwo"],
        "a blank line between two indented lines keeps one block"
    );
    assert_eq!(indented_code_blocks("    a\n\ntext\n\n    b\n"), ["a", "b"]);
    assert!(indented_code_blocks("```\n    fenced and indented\n```\n").is_empty());
    assert!(indented_code_blocks("  two spaces\n   three spaces\n").is_empty());
    assert!(indented_code_blocks("").is_empty());
}

#[test]
fn code_lines_drop_comments_blank_lines_and_inner_attributes() {
    let source = "//! crate docs\n#![forbid(unsafe_code)]\n\n/* block\ncomment */\n// plain\n";
    assert!(code_lines(source).is_empty());
    let with_items = "//! docs\npub fn f() {} // trailing\n/* x */ struct S;\n";
    assert_eq!(code_lines(with_items), ["pub fn f() {}", "struct S;"]);
}

// ---------------------------------------------------------------------------
// Workflow helpers
// ---------------------------------------------------------------------------

fn sample_workflow() -> String {
    format!(
        "name: ci\n\
         on:\n\
         \x20 push:\n\
         \x20   branches: [main]\n\
         \x20 pull_request:\n\
         permissions:\n\
         \x20 contents: read\n\
         jobs:\n\
         \x20 check:\n\
         \x20   runs-on: ubuntu-latest\n\
         \x20   timeout-minutes: 15\n\
         \x20   steps:\n\
         \x20     - uses: actions/checkout@{SAMPLE_SHA} # v4\n\
         \x20     - run: |\n\
         \x20         cargo fmt --all --check\n\
         \x20         cargo clippy --workspace \\\n\
         \x20           --all-targets -- -D warnings\n\
         \x20     # a comment\n"
    )
}

#[test]
fn workflow_helpers_read_triggers_blocks_values_and_commands() {
    let yaml = sample_workflow();

    let on = top_level_block(&yaml, "on").expect("the `on` block");
    let triggers = identifiers(&on);
    assert!(triggers.contains("push") && triggers.contains("pull_request"));
    assert!(
        !triggers.contains("permissions"),
        "the block must end at the next key"
    );

    assert_eq!(key_values(&yaml, "runs-on"), ["ubuntu-latest"]);
    assert_eq!(key_values(&yaml, "timeout-minutes"), ["15"]);
    assert_eq!(
        nested_blocks(&yaml, "permissions"),
        ["permissions: contents: read"]
    );
    assert_eq!(
        uses_references(&yaml),
        [format!("actions/checkout@{SAMPLE_SHA}")]
    );

    let commands = command_lines(&yaml);
    assert!(commands.contains(&"cargo fmt --all --check".to_owned()));
    assert!(commands
        .iter()
        .any(|line| line == "cargo clippy --workspace --all-targets -- -D warnings"));
    assert!(commands.iter().all(|line| !line.starts_with('#')));
}

#[test]
fn pin_check_accepts_full_shas_and_local_actions_only() {
    assert_eq!(
        unpinned_reason(&format!("actions/checkout@{SAMPLE_SHA}")),
        None
    );
    assert_eq!(unpinned_reason("./.github/actions/local"), None);
    let digest = "0123456789abcdef".repeat(4);
    assert_eq!(
        unpinned_reason(&format!("docker://img@sha256:{digest}")),
        None
    );

    for loose in [
        "actions/checkout@v4",
        "actions/checkout@main",
        "actions/checkout",
        "actions/checkout@0123456789abcdef0123456789abcdef0123456",
        "docker://img:latest",
    ] {
        assert!(unpinned_reason(loose).is_some(), "must reject `{loose}`");
    }
}

// ---------------------------------------------------------------------------
// Cargo commands in workflow lines (the `--locked` check)
// ---------------------------------------------------------------------------

#[test]
fn cargo_command_reader_separates_cargo_arguments_from_pass_through_arguments() {
    let runs =
        cargo_invocations("- run: cargo clippy --workspace --all-targets --locked -- -D warnings");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].subcommand, "clippy");
    assert_eq!(
        runs[0].cargo_args,
        ["--workspace", "--all-targets", "--locked"]
    );
    assert_eq!(runs[0].passthrough, ["-D", "warnings"]);
    assert!(runs[0].passes("--locked"));
    assert!(!runs[0].passes("--frozen"));
}

#[test]
fn cargo_command_reader_finds_commands_in_every_shape_a_workflow_writes_them() {
    for (line, subcommand) in [
        ("cargo build --workspace --locked", "build"),
        ("run: cargo test --workspace --locked", "test"),
        ("- run: cargo build --workspace --locked", "build"),
        ("run: \"cargo build --workspace --locked\"", "build"),
        ("run: cargo build --workspace --locked # strict", "build"),
        ("RUSTFLAGS=\"-D warnings\" cargo test --locked", "test"),
        ("cargo +nightly build --workspace --locked", "build"),
        ("cargo fmt --all --check", "fmt"),
    ] {
        let runs = cargo_invocations(line);
        assert_eq!(runs.len(), 1, "one command in `{line}`");
        assert_eq!(runs[0].subcommand, subcommand, "subcommand of `{line}`");
    }

    let chained = cargo_invocations("cargo build --workspace --locked && cargo test --workspace");
    assert_eq!(chained.len(), 2, "one invocation per chained command");
    assert!(
        chained[0].passes("--locked"),
        "the first command passes the flag"
    );
    assert!(
        !chained[1].passes("--locked"),
        "the flag of one command must not count for the next"
    );
}

#[test]
fn cargo_command_reader_does_not_count_flags_that_never_reach_cargo() {
    // The flag is mentioned, but cargo never receives it.
    let in_comment = cargo_invocations("run: cargo build --workspace # --locked");
    assert_eq!(in_comment.len(), 1);
    assert!(
        !in_comment[0].passes("--locked"),
        "a comment is not an argument"
    );

    let after_separator = cargo_invocations("run: cargo test --workspace -- --locked");
    assert_eq!(after_separator.len(), 1);
    assert!(
        !after_separator[0].passes("--locked"),
        "after `--` the flag goes to the test harness, not to cargo"
    );
    assert_eq!(after_separator[0].passthrough, ["--locked"]);

    let missing = cargo_invocations("run: cargo build --workspace");
    assert!(!missing[0].passes("--locked"));

    let lookalike = cargo_invocations("run: cargo build --workspace --locked-ish");
    assert!(
        !lookalike[0].passes("--locked"),
        "only the exact flag counts"
    );
}

#[test]
fn cargo_command_reader_ignores_lines_that_run_nothing() {
    for line in [
        "- name: cargo build --workspace --locked",
        "name: Run cargo test --locked",
        "RUSTFLAGS: -D warnings",
        "- uses: actions/checkout@v4",
        "# cargo build --workspace --locked",
        "run: rustup show",
        "echo hello",
        "cargo",
        "cargo +nightly",
        "",
    ] {
        assert!(
            cargo_invocations(line).is_empty(),
            "`{line}` runs no cargo command"
        );
    }
}

// ---------------------------------------------------------------------------
// What a workflow line runs, and how the events and permissions are read
// ---------------------------------------------------------------------------

#[test]
fn command_text_comes_only_from_run_values_and_plain_lines() {
    assert_eq!(
        shell_command_text("- run: cargo test"),
        Some("cargo test".to_owned())
    );
    assert_eq!(
        shell_command_text("run: \"cargo test\" # why"),
        Some("\"cargo test\"".to_owned())
    );
    assert_eq!(
        shell_command_text("cargo test --locked"),
        Some("cargo test --locked".to_owned()),
        "a plain line is a line of a `run: |` block"
    );
    for line in [
        "- name: cargo test",
        "env: x",
        "- uses: actions/checkout@v4",
        "with:",
        "fetch-depth: 0",
    ] {
        assert_eq!(shell_command_text(line), None, "`{line}` runs nothing");
    }
}

#[test]
fn a_program_and_subcommand_are_run_only_by_a_command() {
    for line in [
        "- run: rustup show",
        "run: rustup show active-toolchain",
        "rustup show",
        "- run: echo hi && rustup show",
        "run: /usr/local/bin/rustup show",
        "run: \"rustup\" show",
    ] {
        assert!(runs_command(line, "rustup", "show"), "`{line}` runs it");
    }
    for line in [
        "- name: rustup show",
        "name: Run rustup show",
        "run: rustup",
        "run: rustup default stable",
        "run: echo rustup; show",
        "run: rustup update && echo show",
        "# rustup show",
        "",
    ] {
        assert!(!runs_command(line, "rustup", "show"), "`{line}` does not");
    }
}

#[test]
fn cargo_subcommands_are_found_past_toolchains_flags_paths_and_substitutions() {
    for (line, expected) in [
        ("run: cargo publish", vec!["publish"]),
        ("run: cargo +nightly publish", vec!["publish"]),
        ("run: cargo --locked publish", vec!["publish"]),
        ("run: cargo +nightly -q --locked publish", vec!["publish"]),
        ("run: /usr/bin/cargo build", vec!["build"]),
        ("run: echo $(cargo publish)", vec!["publish"]),
        ("run: echo `cargo publish`", vec!["publish"]),
        ("run: bash -c \"cargo publish\"", vec!["publish"]),
        ("run: cargo build && cargo test", vec!["build", "test"]),
        (
            "run: cargo fmt; cargo clippy | tee out",
            vec!["fmt", "clippy"],
        ),
        ("run: cargo-publish", vec!["publish"]),
        ("cargo test --workspace", vec!["test"]),
        // The value of a flag is read as the subcommand. The allow-list then refuses it,
        // which is the safe way to be wrong.
        ("run: cargo --color never publish", vec!["never"]),
    ] {
        assert_eq!(cargo_subcommands(line), expected, "`{line}`");
    }
    for line in [
        "- run: |",
        "run: cargo --version",
        "run: cargo",
        "name: cargo publish",
        "# cargo publish",
        "run: echo cargo",
        "run: ls",
        "",
    ] {
        assert!(
            cargo_subcommands(line).is_empty(),
            "`{line}` starts no cargo subcommand"
        );
    }
}

fn event_set(names: &[&str]) -> std::collections::BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn workflow_events_are_read_from_every_form_of_the_on_key() {
    let events = |on: &str| workflow_events(&format!("name: x\n{on}jobs:\n  a:\n    runs-on: x\n"));
    let both = event_set(&["push", "pull_request"]);

    assert_eq!(workflow_events(&sample_workflow()), Ok(both.clone()));
    for (form, on) in [
        (
            "a block mapping with filters",
            "on:\n  push:\n    branches:\n      - main\n    tags: ['v*']\n  pull_request:\n    types: [opened]\n",
        ),
        ("a block sequence", "on:\n  - push\n  - pull_request\n"),
        ("a flow sequence", "on: [push, pull_request]\n"),
        ("quoted names", "on: ['push', \"pull_request\"]\n"),
        (
            "a flow mapping",
            "on: {push: {branches: [main]}, pull_request: {}}\n",
        ),
        ("a comment after the key", "on: # events\n  push:\n  pull_request:\n"),
        ("a quoted key", "\"on\":\n  push:\n  pull_request:\n"),
    ] {
        assert_eq!(events(on), Ok(both.clone()), "{form}");
    }
    assert_eq!(events("on: push\n"), Ok(event_set(&["push"])));
    assert_eq!(
        events("on: [push, workflow_run]\n"),
        Ok(event_set(&["push", "workflow_run"]))
    );
    for (form, on) in [
        ("no on key", "env: x\n"),
        ("an empty on key", "on:\n"),
        ("an unterminated flow sequence", "on: [push\n"),
        ("an unterminated flow mapping", "on: {push: {}\n"),
    ] {
        assert!(
            events(on).is_err(),
            "{form} must be an error, not an empty set"
        );
    }
}

#[test]
fn top_level_permissions_are_read_as_scopes_and_refuse_what_cannot_be_compared() {
    let entry = |scope: &str, access: &str| (scope.to_owned(), access.to_owned());
    assert_eq!(
        top_level_permissions(&sample_workflow()),
        Ok(vec![entry("contents", "read")])
    );
    assert_eq!(
        top_level_permissions("permissions:\n  contents: read # to check out\n  actions: write\n"),
        Ok(vec![entry("contents", "read"), entry("actions", "write")])
    );
    assert_eq!(
        top_level_permissions("permissions: { contents: read, actions: write }\n"),
        Ok(vec![entry("contents", "read"), entry("actions", "write")])
    );
    assert_eq!(top_level_permissions("permissions: {}\n"), Ok(vec![]));
    assert_eq!(top_level_permissions("permissions:\njobs:\n"), Ok(vec![]));
    for (why, text) in [
        ("the read-all shorthand", "permissions: read-all\n"),
        ("the write-all shorthand", "permissions: write-all\n"),
        ("a nested value", "permissions:\n  contents:\n    read: x\n"),
        (
            "a block at job level only",
            "jobs:\n  a:\n    permissions:\n      contents: read\n",
        ),
        ("no block at all", "name: x\n"),
    ] {
        assert!(
            top_level_permissions(text).is_err(),
            "{why} must be an error"
        );
    }
}

// ---------------------------------------------------------------------------
// The dependency graph in Cargo.lock
// ---------------------------------------------------------------------------

/// Lock text in the layout Cargo writes: a header, then one `[[package]]` table per
/// package with a multi-line `dependencies` array when it has any. Samples are rendered
/// through this function so that they cannot drift apart; one test below compares its
/// output with text that Cargo wrote.
fn lock(packages: &[(&str, &[&str])]) -> String {
    let mut text = String::from(
        "# This file is automatically @generated by Cargo.\n\
         # It is not intended for manual editing.\n\
         version = 4\n",
    );
    for (name, dependencies) in packages {
        text.push_str(&format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"0.0.0\"\n"
        ));
        if !dependencies.is_empty() {
            text.push_str("dependencies = [\n");
            for dependency in *dependencies {
                text.push_str(&format!(" \"{dependency}\",\n"));
            }
            text.push_str("]\n");
        }
    }
    text
}

fn graph(packages: &[(&str, &[&str])]) -> LockGraph {
    LockGraph::parse(&lock(packages)).expect("the sample lock text is well formed")
}

/// The skeleton as it is meant to be: three packages and no edge.
fn clean_graph() -> LockGraph {
    graph(&[(TOOL, &[]), (FACADE, &[]), (MACROS, &[])])
}

/// What Cargo wrote for a facade that renames its macros dependency
/// (`sm = { package = "steamroller-macros", path = ".." }`) and a tool that renames its
/// facade dependency (`runtime = { package = "steamroller", path = ".." }`). Neither
/// alias appears: the lock names the real packages.
const LOCK_WITH_RENAMED_DEPENDENCIES: &str = r##"# This file is automatically @generated by Cargo.
# It is not intended for manual editing.
version = 4

[[package]]
name = "cargo-steamroller"
version = "0.0.0"
dependencies = [
 "steamroller",
]

[[package]]
name = "steamroller"
version = "0.0.0"
dependencies = [
 "steamroller-macros",
]

[[package]]
name = "steamroller-macros"
version = "0.0.0"
"##;

/// What Cargo wrote for a facade that depends on the macros crate while the macros crate
/// depends back on the facade as a development dependency, a cycle that Cargo accepts.
const LOCK_WITH_A_DEV_DEPENDENCY_CYCLE: &str = r##"# This file is automatically @generated by Cargo.
# It is not intended for manual editing.
version = 4

[[package]]
name = "cargo-steamroller"
version = "0.0.0"

[[package]]
name = "steamroller"
version = "0.0.0"
dependencies = [
 "steamroller-macros",
]

[[package]]
name = "steamroller-macros"
version = "0.0.0"
dependencies = [
 "steamroller",
]
"##;

/// Registry and git packages in the forms Cargo writes them. The checksum is made up.
const LOCK_WITH_EXTERNAL_PACKAGES: &str = r##"# This file is automatically @generated by Cargo.
version = 4

[[package]]
name = "steamroller-macros"
version = "0.0.0"
dependencies = [
 "proc-macro2",
 "quote",
 "syn 2.0.60 (registry+https://github.com/rust-lang/crates.io-index)",
 "tuning 0.3.0 (git+https://example.org/tuning?branch=main#0123456789abcdef0123456789abcdef01234567)",
]

[[package]]
name = "proc-macro2"
version = "1.0.86"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "0000000000000000000000000000000000000000000000000000000000000000"
dependencies = [
 "unicode-ident",
]

[[package]]
name = "quote"
version = "1.0.36"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "0000000000000000000000000000000000000000000000000000000000000000"
dependencies = [
 "proc-macro2",
]

[[package]]
name = "tuning"
version = "0.3.0"
source = "git+https://example.org/tuning?branch=main#0123456789abcdef0123456789abcdef01234567"

[[package]]
name = "unicode-ident"
version = "1.0.12"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "0000000000000000000000000000000000000000000000000000000000000000"
"##;

fn names(set: std::collections::BTreeSet<String>) -> Vec<String> {
    set.into_iter().collect()
}

#[test]
fn lock_reader_reads_every_form_of_dependency_entry_that_cargo_writes() {
    let external = LockGraph::parse(LOCK_WITH_EXTERNAL_PACKAGES).expect("a well-formed lock");
    assert!(external.has_package(MACROS) && external.has_package("tuning"));
    assert!(
        !external.has_package("syn"),
        "`syn` is only listed as a dependency here, not as a package of its own"
    );
    // `name`, `name version (registry source)` and `name version (git source with #)`.
    assert_eq!(
        names(external.dependencies_of(MACROS)),
        ["proc-macro2", "quote", "syn", "tuning"]
    );
    assert_eq!(names(external.dependencies_of("quote")), ["proc-macro2"]);
    assert_eq!(
        names(external.dependents_of("proc-macro2")),
        ["quote", MACROS]
    );
    assert!(external.dependencies_of("unicode-ident").is_empty());
    assert!(external.dependencies_of("not-in-the-lock").is_empty());
}

#[test]
fn lock_renderer_writes_what_cargo_writes() {
    // Pins the renderer used by the samples below to text that Cargo itself produced.
    assert_eq!(
        lock(&[(TOOL, &[FACADE]), (FACADE, &[MACROS]), (MACROS, &[]),]),
        LOCK_WITH_RENAMED_DEPENDENCIES
    );
    assert_eq!(
        lock(&[(TOOL, &[]), (FACADE, &[MACROS]), (MACROS, &[FACADE])]),
        LOCK_WITH_A_DEV_DEPENDENCY_CYCLE
    );
}

#[test]
fn lock_reader_refuses_text_it_cannot_trust() {
    assert!(
        LockGraph::parse(&lock(&[(TOOL, &[])])).is_ok(),
        "the refusals below must not be a blanket refusal"
    );
    for (why, text) in [
        ("empty text", ""),
        ("a header and no package", "version = 4\n"),
        (
            "a package without a name",
            "[[package]]\nversion = \"0.0.0\"\n",
        ),
        ("a package with an empty name", "[[package]]\nname = \"\"\n"),
        (
            "dependencies that are a string",
            "[[package]]\nname = \"a\"\ndependencies = \"b\"\n",
        ),
        (
            "dependencies that are numbers",
            "[[package]]\nname = \"a\"\ndependencies = [1, 2]\n",
        ),
        (
            "an entry that is empty",
            "[[package]]\nname = \"a\"\ndependencies = [\"\"]\n",
        ),
        (
            "an entry that starts with a source, not a name",
            "[[package]]\nname = \"a\"\ndependencies = [\"(registry+https://example.org)\"]\n",
        ),
    ] {
        assert!(LockGraph::parse(text).is_err(), "must refuse {why}");
    }
}

#[test]
fn renamed_dependency_is_invisible_to_manifest_keys_but_recorded_in_the_lock() {
    // A manifest can name the dependency anything: the key is the alias.
    let manifest = Toml::parse(
        "[package]\nname = \"steamroller\"\n\n[dependencies]\n\
         sm = { package = \"steamroller-macros\", path = \"../steamroller-macros\" }\n",
    );
    let keys: Vec<&str> = manifest
        .table("dependencies")
        .expect("the dependencies table")
        .entries
        .iter()
        .map(|(key, _)| key.as_str())
        .collect();
    assert_eq!(keys, ["sm"], "a key-name check sees only the alias");

    // The lock that Cargo wrote for such manifests names the real packages.
    let renamed = LockGraph::parse(LOCK_WITH_RENAMED_DEPENDENCIES).expect("a well-formed lock");
    let problems = edge_table_problems(&renamed, &WORKSPACE, &[]);
    assert_eq!(
        problems.len(),
        2,
        "both renamed edges must be reported: {problems:?}"
    );
    assert!(problems
        .iter()
        .any(|p| p.contains("`steamroller` depends on `steamroller-macros`")));
    assert!(problems
        .iter()
        .any(|p| p.contains("`cargo-steamroller` depends on `steamroller`")));
}

#[test]
fn edge_table_check_reports_unlisted_and_missing_edges_and_accepts_exact_matches() {
    // Clean graph, empty table.
    assert!(edge_table_problems(&clean_graph(), &WORKSPACE, &[]).is_empty());

    // An edge the table does not list.
    let facade_to_macros = graph(&[(TOOL, &[]), (FACADE, &[MACROS]), (MACROS, &[])]);
    let unlisted = edge_table_problems(&facade_to_macros, &WORKSPACE, &[]);
    assert_eq!(unlisted.len(), 1, "{unlisted:?}");
    assert!(unlisted[0].contains("does not list"), "{unlisted:?}");

    // The same edge, listed: acceptable, and nothing else is.
    let table = [(FACADE, MACROS)];
    assert!(edge_table_problems(&facade_to_macros, &WORKSPACE, &table).is_empty());

    // A listed edge that the lock does not record.
    let missing = edge_table_problems(&clean_graph(), &WORKSPACE, &table);
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert!(missing[0].contains("does not record"), "{missing:?}");

    // The right edge plus a wrong one: only the wrong one is reported.
    let extra = graph(&[(TOOL, &[FACADE]), (FACADE, &[MACROS]), (MACROS, &[])]);
    let wrong = edge_table_problems(&extra, &WORKSPACE, &table);
    assert_eq!(wrong.len(), 1, "{wrong:?}");
    assert!(wrong[0].contains("`cargo-steamroller` depends on `steamroller`"));

    // Edges to packages outside the workspace are not workspace edges.
    let external = graph(&[(TOOL, &["clap"]), (FACADE, &[]), (MACROS, &["syn"])]);
    assert!(edge_table_problems(&external, &WORKSPACE, &[]).is_empty());
}

#[test]
fn reach_check_follows_chains_through_other_packages_and_reports_the_shortest() {
    let library_crates = [FACADE, MACROS];

    // Direct.
    let direct = graph(&[(TOOL, &[FACADE]), (FACADE, &[]), (MACROS, &[])]);
    let direct_problems = forbidden_reach_problems(&direct, TOOL, &library_crates);
    assert_eq!(direct_problems.len(), 1, "{direct_problems:?}");
    assert!(direct_problems[0].contains("cargo-steamroller -> steamroller"));

    // Through a package that is not a workspace member: the direct-edge check on the
    // workspace names sees nothing, the reach check does.
    let transitive = graph(&[
        (TOOL, &["helper"]),
        ("helper", &[FACADE]),
        (FACADE, &[]),
        (MACROS, &[]),
    ]);
    assert!(
        edge_table_problems(&transitive, &WORKSPACE, &[]).is_empty(),
        "no edge connects two workspace packages directly"
    );
    let transitive_problems = forbidden_reach_problems(&transitive, TOOL, &library_crates);
    assert_eq!(transitive_problems.len(), 1, "{transitive_problems:?}");
    assert!(
        transitive_problems[0].contains("cargo-steamroller -> helper -> steamroller"),
        "{transitive_problems:?}"
    );

    // Both library crates, one directly and one two hops away; and where two routes
    // lead to one target, the shorter is reported.
    let both = graph(&[
        (TOOL, &["a", "b", MACROS]),
        ("a", &["c"]),
        ("c", &[FACADE]),
        ("b", &[FACADE]),
        (FACADE, &[]),
        (MACROS, &[]),
    ]);
    let both_problems = forbidden_reach_problems(&both, TOOL, &library_crates);
    assert_eq!(both_problems.len(), 2, "{both_problems:?}");
    assert!(both_problems
        .iter()
        .any(|p| p.contains("cargo-steamroller -> b -> steamroller")));
    assert!(both_problems
        .iter()
        .any(|p| p.contains("cargo-steamroller -> steamroller-macros")));
    assert!(
        both_problems.iter().all(|p| !p.contains("-> c ->")),
        "the longer route must not be the one reported: {both_problems:?}"
    );
}

#[test]
fn reach_check_stays_quiet_for_a_clean_graph_and_survives_cycles_elsewhere() {
    let library_crates = [FACADE, MACROS];
    assert!(forbidden_reach_problems(&clean_graph(), TOOL, &library_crates).is_empty());

    // The library crates may depend on each other as far as this check goes (other
    // checks own that); only what the tool can reach matters.
    let libraries_linked = graph(&[(TOOL, &[]), (FACADE, &[MACROS]), (MACROS, &[])]);
    assert!(forbidden_reach_problems(&libraries_linked, TOOL, &library_crates).is_empty());

    // A cycle among packages the tool reaches must not hang the walk, and must not be
    // mistaken for a route to a library crate.
    let cyclic_elsewhere = graph(&[
        (TOOL, &["x"]),
        ("x", &["y"]),
        ("y", &["x"]),
        (FACADE, &[]),
        (MACROS, &[]),
    ]);
    assert!(forbidden_reach_problems(&cyclic_elsewhere, TOOL, &library_crates).is_empty());

    // A package the lock does not list reaches nothing.
    assert!(
        forbidden_reach_problems(&clean_graph(), "not-in-the-lock", &library_crates).is_empty()
    );
}

#[test]
fn leaf_check_flags_a_macros_to_facade_cycle_even_when_it_runs_through_a_dev_dependency() {
    // The macros crate depends on the facade (and, as the facade re-exports the macros,
    // the facade on the macros crate): the shape that later fails as a cyclic dependency.
    let cycle = LockGraph::parse(LOCK_WITH_A_DEV_DEPENDENCY_CYCLE).expect("a well-formed lock");
    let problems = leaf_problems(&cycle, MACROS, &WORKSPACE);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("`steamroller-macros` depends on the workspace package `steamroller`")
    );

    // With the table of the slice that adds the re-export, the leaf check still fires,
    // and the table check reports the same offending edge and no other.
    let slice_with_reexport = [(FACADE, MACROS)];
    let table_problems = edge_table_problems(&cycle, &WORKSPACE, &slice_with_reexport);
    assert_eq!(table_problems.len(), 1, "{table_problems:?}");
    assert!(table_problems[0].contains("`steamroller-macros` depends on `steamroller`"));

    // The same without the facade edge: macros -> facade alone.
    let one_way = graph(&[(TOOL, &[]), (FACADE, &[]), (MACROS, &[FACADE])]);
    assert_eq!(leaf_problems(&one_way, MACROS, &WORKSPACE).len(), 1);
}

#[test]
fn leaf_check_accepts_a_macros_crate_with_only_external_dependencies() {
    assert!(leaf_problems(&clean_graph(), MACROS, &WORKSPACE).is_empty());
    let external = LockGraph::parse(LOCK_WITH_EXTERNAL_PACKAGES).expect("a well-formed lock");
    assert_eq!(
        names(external.dependencies_of(MACROS)).len(),
        4,
        "the macros crate does depend on packages"
    );
    assert!(
        leaf_problems(&external, MACROS, &WORKSPACE).is_empty(),
        "external dependencies do not make it a non-leaf"
    );
    // The facade may depend on the macros crate: the leaf check is about the macros crate.
    let facade_to_macros = graph(&[(TOOL, &[]), (FACADE, &[MACROS]), (MACROS, &[])]);
    assert!(leaf_problems(&facade_to_macros, MACROS, &WORKSPACE).is_empty());
}

#[test]
fn dependents_check_flags_any_package_that_depends_on_the_tool() {
    assert!(dependent_problems(&clean_graph(), TOOL).is_empty());
    let depended_on = graph(&[(TOOL, &[]), (FACADE, &[TOOL]), (MACROS, &[])]);
    let problems = dependent_problems(&depended_on, TOOL);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("`steamroller` depends on `cargo-steamroller`"));
    // An edge between the library crates is not a dependency on the tool.
    let libraries_linked = graph(&[(TOOL, &[]), (FACADE, &[MACROS]), (MACROS, &[])]);
    assert!(dependent_problems(&libraries_linked, TOOL).is_empty());
}

#[test]
fn missing_package_check_reports_workspace_packages_the_lock_does_not_list() {
    assert!(missing_packages(&clean_graph(), &WORKSPACE).is_empty());
    let lock_with_only_the_tool = graph(&[(TOOL, &[])]);
    assert_eq!(
        missing_packages(&lock_with_only_the_tool, &WORKSPACE),
        [FACADE, MACROS]
    );
    // A package that is only listed as somebody's dependency is not a package of the lock.
    let dangling = graph(&[(TOOL, &[FACADE]), (MACROS, &[])]);
    assert_eq!(missing_packages(&dangling, &WORKSPACE), [FACADE]);
}

#[test]
fn registry_package_that_shares_a_workspace_name_is_reported_and_not_ignored() {
    // Packages are identified by name. A registry package called `steamroller` that the
    // tool pulls in is therefore reported as reaching the facade: a false alarm is
    // acceptable here, a silent pass is not.
    let namesake = LockGraph::parse(&format!(
        "{}\n[[package]]\nname = \"clap\"\nversion = \"4.0.0\"\ndependencies = [\n \
         \"steamroller 0.1.0 (registry+https://github.com/rust-lang/crates.io-index)\",\n]\n",
        lock(&[(TOOL, &["clap"]), (FACADE, &[]), (MACROS, &[])])
    ))
    .expect("a well-formed lock");
    let problems = forbidden_reach_problems(&namesake, TOOL, &[FACADE, MACROS]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("cargo-steamroller -> clap -> steamroller"));
}
