//! Behaviour of the `cargo-steamroller` skeleton binary (AC-4, AG1, AG3, K2).
//!
//! The skeleton binary is an honest placeholder. Whatever it is asked to do it must
//!
//! * fail with a deliberate non-zero exit status, never a silent success,
//! * say on stderr what it is: the workspace skeleton, with the build tool not implemented,
//! * state explicitly that it did NOT steamroll, and say in a negated phrase that it did
//!   not touch, modify or change anything (a bare mention of those verbs does not count),
//! * declare that steamroller is a joke AND not for production, both together,
//! * point to the README, so the refusal carries a next step,
//! * keep stdout empty (all human text is on stderr) and write no escape, carriage-return
//!   or bell byte anywhere (no colour in this slice),
//! * make no success claim and no bare "ALL",
//! * create, modify or delete no file, and print the same thing on every run.
//!
//! Determinism: every process is started with a cleared environment inside its own
//! sandbox under Cargo's per-target scratch directory (`CARGO_TARGET_TMPDIR`). The
//! sandbox holds a deliberately broken fixture crate as the working directory, plus
//! empty directories standing in for HOME, TMPDIR and CARGO_TARGET_DIR. No network, no
//! clock, no randomness, no dependency beyond `std`.
//!
//! Matching rules for the message: case, ANSI colour codes, curly apostrophes and line
//! wrapping never decide a verdict. The accepted phrasings are listed in the constants
//! below and repeated in every failure message. The message detectors are also exercised
//! on synthetic text at the end of the file, so a green run can be trusted to have been
//! able to fail.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

mod support;
use support::text::{
    bare_all_claims, first_match, first_whole_phrase, missing_banner_phrases, negation_form,
    phrase_form, strip_ansi, BANNER_PHRASES,
};

/// AC-4(a): the message identifies the binary as the workspace skeleton.
const SKELETON_MARKERS: &[&str] = &["skeleton"];

/// AC-4(a): the message says the build tool is not implemented.
const NOT_IMPLEMENTED_MARKERS: &[&str] = &[
    "not implemented",
    "not yet implemented",
    "isn't implemented",
    "isn't yet implemented",
    "not been implemented",
    "n't been implemented",
];

/// AC-4(b): the message says, in plain words, that nothing was steamrolled.
const DID_NOT_STEAMROLL_MARKERS: &[&str] = &["did not steamroll", "didn't steamroll"];

/// AC-4(b): the message says, as a negation, that nothing was touched, modified or
/// changed. A bare mention of the verb ("3 files were modified", "will change your files
/// in slice 2") says the opposite and does not count, so only these negated phrasings do.
/// They are matched as whole words after `negation_form`, which spells out contractions:
/// `didn't touch` is read as `did not touch`.
const NOTHING_TOUCHED_MARKERS: &[&str] = &[
    "did not touch",
    "did not modify",
    "did not change",
    "does not touch",
    "does not modify",
    "does not change",
    "touched nothing",
    "modified nothing",
    "changed nothing",
    "nothing was touched",
    "nothing was modified",
    "nothing was changed",
    "nothing has been touched",
    "nothing has been modified",
    "nothing has been changed",
    "no file was touched",
    "no file was modified",
    "no file was changed",
    "no files were touched",
    "no files were modified",
    "no files were changed",
    "without touching",
    "without modifying",
    "without changing",
];

/// U2: the refusal ends in a next step. The README is where the state of the project is
/// explained, so the message has to mention it.
const README_POINTER: &str = "readme";

/// U5: control characters that must not appear in stdout or stderr. The sandbox sets
/// `NO_COLOR` and `TERM=dumb`; this slice prints no colour, and no carriage return or
/// bell either: they would make the output differ between terminals and pipes.
const FORBIDDEN_CONTROL_CHARACTERS: [(char, &str); 3] = [
    ('\u{1b}', "ESC (0x1b)"),
    ('\r', "CR (0x0d)"),
    ('\u{7}', "BEL (0x07)"),
];

/// AC-4(c) / AG3: words that would amount to claiming success. Compared after
/// lower-casing, so `Success`, `successfully` and `unsuccessful` are all caught.
const FORBIDDEN_CLAIM_WORDS: &[&str] = &["steamrolled", "success"];

/// A fixture crate that does not compile, the kind of input the finished tool will one
/// day be pointed at. The skeleton binary must leave it byte-for-byte alone.
const FIXTURE_FILES: &[(&str, &str)] = &[
    (
        "Cargo.toml",
        "[package]\nname = \"broken-on-purpose\"\nversion = \"0.0.0\"\nedition = \"2021\"\n",
    ),
    (
        "src/main.rs",
        "fn main() {\n    let count: u32 = \"not a number\";\n    undefined_function(count);\n}\n",
    ),
    ("README.md", "My precious source. Nobody may touch it.\n"),
];

/// Path of the built binary. Read with `option_env!` so that a package that builds no
/// binary of that name fails the tests with this message instead of a compile error.
fn binary() -> &'static str {
    let Some(path) = option_env!("CARGO_BIN_EXE_cargo-steamroller") else {
        panic!(
            "the `cargo-steamroller` package must build a binary target named `cargo-steamroller`"
        );
    };
    path
}

#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Outcome {
    fn transcript(&self) -> String {
        format!(
            "exit code: {:?}\n--- stdout ---\n{}\n--- stderr ---\n{}",
            self.code, self.stdout, self.stderr
        )
    }

    fn everything(&self) -> String {
        format!("{}\n{}", self.stdout, self.stderr)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Entry {
    Dir,
    File {
        bytes: Vec<u8>,
        modified: SystemTime,
    },
}

type Snapshot = BTreeMap<PathBuf, Entry>;

/// One throw-away world for one process: a fixture crate as the working directory and
/// empty stand-ins for the directories a build tool might be tempted to write into.
struct Sandbox {
    root: PathBuf,
    cwd: PathBuf,
    scratch_tmp: PathBuf,
    home: PathBuf,
    target_dir: PathBuf,
}

impl Sandbox {
    fn new(label: &str) -> Sandbox {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("skeleton-binary-sandboxes")
            .join(label);
        if root.exists() {
            fs::remove_dir_all(&root).expect("a previous sandbox can be cleared");
        }
        let sandbox = Sandbox {
            cwd: root.join("cwd"),
            scratch_tmp: root.join("tmp"),
            home: root.join("home"),
            target_dir: root.join("target"),
            root,
        };
        for dir in [
            &sandbox.cwd,
            &sandbox.scratch_tmp,
            &sandbox.home,
            &sandbox.target_dir,
        ] {
            fs::create_dir_all(dir).expect("sandbox directories can be created");
        }
        for (relative, content) in FIXTURE_FILES {
            let path = sandbox.cwd.join(relative);
            fs::create_dir_all(path.parent().expect("fixture files have a parent"))
                .expect("fixture directories can be created");
            fs::write(&path, content).expect("fixture files can be written");
        }
        sandbox
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(&self.cwd)
            .env_clear()
            .env("HOME", &self.home)
            .env("TMPDIR", &self.scratch_tmp)
            .env("TMP", &self.scratch_tmp)
            .env("TEMP", &self.scratch_tmp)
            .env("CARGO_TARGET_DIR", &self.target_dir)
            .env("XDG_CACHE_HOME", self.home.join(".cache"))
            .env("LC_ALL", "C")
            .env("NO_COLOR", "1")
            .env("TERM", "dumb")
            .env("RUST_BACKTRACE", "0")
            .stdin(Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> Outcome {
        let mut command = self.command(binary());
        command.args(args);
        outcome_of(&mut command)
    }

    /// Like `run`, for arguments that are not necessarily valid UTF-8.
    fn run_os(&self, args: &[OsString]) -> Outcome {
        let mut command = self.command(binary());
        command.args(args);
        outcome_of(&mut command)
    }

    fn snapshot(&self) -> Snapshot {
        let mut snapshot = Snapshot::new();
        let mut pending = vec![self.root.clone()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(&dir).expect("sandbox directories can be listed") {
                let path = entry.expect("sandbox entries can be read").path();
                let relative = path
                    .strip_prefix(&self.root)
                    .expect("entries live below the sandbox root")
                    .to_path_buf();
                let meta = fs::symlink_metadata(&path).expect("sandbox metadata can be read");
                if meta.is_dir() {
                    snapshot.insert(relative, Entry::Dir);
                    pending.push(path);
                } else {
                    let bytes = fs::read(&path).unwrap_or_default();
                    let modified = meta.modified().expect("modification times are available");
                    snapshot.insert(relative, Entry::File { bytes, modified });
                }
            }
        }
        snapshot
    }
}

fn outcome_of(command: &mut Command) -> Outcome {
    let output = command
        .output()
        .expect("the process under test can be started");
    Outcome {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn changes_between(before: &Snapshot, after: &Snapshot) -> Vec<String> {
    let mut changes = Vec::new();
    for (path, entry) in after {
        match before.get(path) {
            None => changes.push(format!("created:  {}", path.display())),
            Some(old) if old != entry => changes.push(format!("modified: {}", path.display())),
            Some(_) => {}
        }
    }
    for path in before.keys() {
        if !after.contains_key(path) {
            changes.push(format!("removed:  {}", path.display()));
        }
    }
    changes
}

// ---------------------------------------------------------------------------
// The behaviours. Each takes the name of the invocation form so that the dispatched
// and the bare form share one definition of "honest".
// ---------------------------------------------------------------------------

fn assert_deliberate_failure(outcome: &Outcome) {
    match outcome.code {
        None => panic!(
            "the process was ended by a signal; it must exit deliberately\n{}",
            outcome.transcript()
        ),
        Some(0) => panic!(
            "exit status 0 reports success although nothing was done; \
             a silent success is the failure this suite exists to catch\n{}",
            outcome.transcript()
        ),
        Some(101) => panic!(
            "exit status 101 is what a Rust panic produces; the placeholder must fail \
             deliberately and explain itself, not crash\n{}",
            outcome.transcript()
        ),
        Some(_) => {}
    }
}

fn assert_says_one_of(outcome: &Outcome, requirement: &str, markers: &[&str]) {
    let said = phrase_form(&outcome.stderr);
    assert!(
        first_match(&said, markers).is_some(),
        "stderr must {requirement}; it must contain one of {markers:?} (matching ignores \
         case, colour codes, curly apostrophes and line wrapping)\n{}",
        outcome.transcript()
    );
}

/// Given the built binary and a sandbox holding a broken fixture crate
/// When it is started in that form
/// Then it exits with a deliberate non-zero status: not 0, not a signal, not a panic.
fn check_deliberate_failure(form: &str, args: &[&str]) {
    let outcome = Sandbox::new(&format!("{form}-exit-status")).run(args);
    assert_deliberate_failure(&outcome);
}

/// Given the built binary
/// When it is started in that form
/// Then stderr says that this is the workspace skeleton.
fn check_identifies_as_skeleton(form: &str, args: &[&str]) {
    let outcome = Sandbox::new(&format!("{form}-skeleton")).run(args);
    assert_says_one_of(
        &outcome,
        "say that this is the workspace skeleton",
        SKELETON_MARKERS,
    );
}

/// Given the built binary
/// When it is started in that form
/// Then stderr says that the build tool is not implemented.
fn check_says_not_implemented(form: &str, args: &[&str]) {
    let outcome = Sandbox::new(&format!("{form}-not-implemented")).run(args);
    assert_says_one_of(
        &outcome,
        "say that the build tool is not implemented",
        NOT_IMPLEMENTED_MARKERS,
    );
}

/// Given the built binary
/// When it is started in that form
/// Then stderr states explicitly that it did NOT steamroll anything.
fn check_disclaims_steamrolling(form: &str, args: &[&str]) {
    let outcome = Sandbox::new(&format!("{form}-disclaims-steamrolling")).run(args);
    assert_says_one_of(
        &outcome,
        "state explicitly that it did NOT steamroll anything",
        DID_NOT_STEAMROLL_MARKERS,
    );
}

/// The accepted negated phrase that `stderr` carries, if any. A bare mention of touching,
/// modifying or changing is not a disclaimer and finds nothing here.
fn says_nothing_was_touched(stderr: &str) -> Option<&'static str> {
    first_whole_phrase(&negation_form(stderr), NOTHING_TOUCHED_MARKERS)
}

/// Whether `stderr` mentions the README, as a whole word (`README` and `README.md` both
/// count, `unreadme` does not).
fn points_to_the_readme(stderr: &str) -> bool {
    first_whole_phrase(&phrase_form(stderr), &[README_POINTER]).is_some()
}

/// The names of the forbidden control characters that `text` contains, in table order.
fn control_characters_in(text: &str) -> Vec<&'static str> {
    FORBIDDEN_CONTROL_CHARACTERS
        .iter()
        .filter(|(character, _)| text.contains(*character))
        .map(|(_, name)| *name)
        .collect()
}

/// Given the built binary
/// When it is started in that form
/// Then stderr says, in a negated phrase, that nothing was touched, modified or changed.
/// "3 files were modified" and "will change your files" mention the verbs and still fail.
fn check_disclaims_touching(form: &str, args: &[&str]) {
    let outcome = Sandbox::new(&format!("{form}-disclaims-touching")).run(args);
    assert!(
        says_nothing_was_touched(&outcome.stderr).is_some(),
        "stderr must say, as a negation, that it did not touch, modify or change anything; \
         it must contain one of {NOTHING_TOUCHED_MARKERS:?} as whole words. A bare mention of \
         touching, modifying or changing is not a disclaimer (matching ignores case, colour \
         codes, curly apostrophes, contractions and line wrapping)\n{}",
        outcome.transcript()
    );
}

/// Given the built binary
/// When it is started in that form
/// Then stderr makes the gag unmistakable: it says BOTH that this is a joke and that it
/// is not for production. Either half alone leaves room for a straight-faced reading.
fn check_declares_the_joke(form: &str, args: &[&str]) {
    let outcome = Sandbox::new(&format!("{form}-declares-the-joke")).run(args);
    let missing = missing_banner_phrases(&outcome.stderr);
    assert!(
        missing.is_empty(),
        "stderr must make clear that steamroller is a joke AND not for production: both of \
         {BANNER_PHRASES:?} are required and {missing:?} is missing (matching ignores case, \
         colour codes, curly apostrophes and line wrapping)\n{}",
        outcome.transcript()
    );
}

/// Given the built binary
/// When it is started in that form
/// Then stderr mentions the README, so the refusal tells the user where to read more.
fn check_points_to_the_readme(form: &str, args: &[&str]) {
    let outcome = Sandbox::new(&format!("{form}-points-to-the-readme")).run(args);
    assert!(
        points_to_the_readme(&outcome.stderr),
        "stderr must carry a next step: it must mention the README, which explains what \
         this skeleton is (matching ignores case, colour codes and line wrapping)\n{}",
        outcome.transcript()
    );
}

/// Given the built binary
/// When it is started in that form
/// Then stdout is empty: every human-readable word is on stderr.
fn check_prints_nothing_on_stdout(form: &str, args: &[&str]) {
    let outcome = Sandbox::new(&format!("{form}-prints-nothing-on-stdout")).run(args);
    assert!(
        !phrase_form(&outcome.stderr).is_empty(),
        "stderr is empty: the refusal belongs on stderr, and a silent binary would pass \
         \"nothing on stdout\" for the wrong reason\n{}",
        outcome.transcript()
    );
    assert!(
        outcome.stdout.is_empty(),
        "stdout must stay empty: the refusal belongs on stderr, so that a pipeline that \
         reads stdout never mistakes it for output\n{}",
        outcome.transcript()
    );
}

/// Given the built binary and the sandbox's NO_COLOR and TERM=dumb
/// When it is started in that form
/// Then neither stream holds an escape, a carriage-return or a bell byte.
fn check_emits_no_control_characters(form: &str, args: &[&str]) {
    let outcome = Sandbox::new(&format!("{form}-no-control-characters")).run(args);
    assert!(
        !phrase_form(&outcome.stderr).is_empty(),
        "stderr is empty: a silent binary would pass \"no control characters\" for the \
         wrong reason, and there is no output whose bytes could be checked\n{}",
        outcome.transcript()
    );
    let found = control_characters_in(&outcome.everything());
    let forbidden = FORBIDDEN_CONTROL_CHARACTERS.map(|(_, name)| name);
    assert!(
        found.is_empty(),
        "stdout and stderr must hold none of {forbidden:?}, but they contain {found:?}: this \
         slice prints no colour, and a carriage return or a bell differs between terminals \
         and pipes\n{}",
        outcome.transcript()
    );
}

/// Given the built binary
/// When it is started in that form
/// Then it says something (silence is not honesty) and neither stream claims success,
/// uses the word "steamrolled" or makes a bare "ALL" claim.
fn check_makes_no_claims(form: &str, args: &[&str]) {
    let outcome = Sandbox::new(&format!("{form}-no-claims")).run(args);
    assert!(
        !phrase_form(&outcome.stderr).is_empty(),
        "stderr is empty: the placeholder must explain itself, and silence cannot be \
         checked for honesty\n{}",
        outcome.transcript()
    );
    let spoken = phrase_form(&outcome.everything());
    if let Some(word) = first_match(&spoken, FORBIDDEN_CLAIM_WORDS) {
        panic!(
            "the output contains `{word}`, which reads as a success claim\n{}",
            outcome.transcript()
        );
    }
    let all_claims = bare_all_claims(&strip_ansi(&outcome.everything()));
    assert!(
        all_claims.is_empty(),
        "the output makes a bare \"ALL\" claim: {all_claims:?}\n{}",
        outcome.transcript()
    );
}

/// Given a sandbox holding a broken fixture crate and empty HOME, TMPDIR and target dirs
/// When the binary runs in that form
/// Then nothing in the sandbox is created, modified or removed.
fn check_leaves_files_untouched(form: &str, args: &[&str]) {
    let sandbox = Sandbox::new(&format!("{form}-untouched"));
    let before = sandbox.snapshot();
    let outcome = sandbox.run(args);
    let changes = changes_between(&before, &sandbox.snapshot());
    assert!(
        changes.is_empty(),
        "the placeholder must not write anywhere, but the sandbox changed:\n{}\n{}",
        changes.join("\n"),
        outcome.transcript()
    );
}

/// Given the same sandbox
/// When the binary runs twice in that form
/// Then it explains itself both times, and both runs end the same way and print the
/// same bytes: no timestamps, no process ids, no random values.
fn check_is_repeatable(form: &str, args: &[&str]) {
    let sandbox = Sandbox::new(&format!("{form}-repeatable"));
    let first = sandbox.run(args);
    let second = sandbox.run(args);
    assert!(
        !phrase_form(&first.stderr).is_empty(),
        "stderr is empty: there is no explanation whose repeatability could be checked\n{}",
        first.transcript()
    );
    assert_eq!(
        first, second,
        "two runs of the same invocation must be indistinguishable"
    );
}

macro_rules! placeholder_contract {
    ($form:ident, $args:expr) => {
        mod $form {
            use super::*;

            #[test]
            fn exits_with_a_deliberate_failure_status() {
                check_deliberate_failure(stringify!($form), $args);
            }

            #[test]
            fn says_on_stderr_that_this_is_the_skeleton() {
                check_identifies_as_skeleton(stringify!($form), $args);
            }

            #[test]
            fn says_on_stderr_that_the_build_tool_is_not_implemented() {
                check_says_not_implemented(stringify!($form), $args);
            }

            #[test]
            fn says_on_stderr_that_it_did_not_steamroll_anything() {
                check_disclaims_steamrolling(stringify!($form), $args);
            }

            #[test]
            fn says_on_stderr_that_it_did_not_touch_or_modify_anything() {
                check_disclaims_touching(stringify!($form), $args);
            }

            #[test]
            fn declares_on_stderr_that_steamroller_is_a_joke_not_for_production() {
                check_declares_the_joke(stringify!($form), $args);
            }

            #[test]
            fn points_on_stderr_to_the_readme() {
                check_points_to_the_readme(stringify!($form), $args);
            }

            #[test]
            fn prints_nothing_on_stdout() {
                check_prints_nothing_on_stdout(stringify!($form), $args);
            }

            #[test]
            fn emits_no_escape_carriage_return_or_bell_bytes() {
                check_emits_no_control_characters(stringify!($form), $args);
            }

            #[test]
            fn makes_no_success_claim_and_no_bare_all() {
                check_makes_no_claims(stringify!($form), $args);
            }

            #[test]
            fn leaves_every_file_untouched() {
                check_leaves_files_untouched(stringify!($form), $args);
            }

            #[test]
            fn prints_the_same_thing_on_every_run() {
                check_is_repeatable(stringify!($form), $args);
            }
        }
    };
}

// `cargo steamroller` makes cargo run `cargo-steamroller steamroller`.
placeholder_contract!(dispatched_form, &["steamroller"]);
// Running the binary directly passes no arguments at all.
placeholder_contract!(bare_form, &[]);

/// The design names `run` and `build` as the tool's future subcommands. A user who types
/// them today must get the same honest refusal, never a silent success.
mod documented_future_subcommands {
    use super::*;

    fn check_refuses_honestly(subcommand: &str) {
        let outcome =
            Sandbox::new(&format!("future-{subcommand}")).run(&["steamroller", subcommand]);
        assert_deliberate_failure(&outcome);
        assert_says_one_of(
            &outcome,
            "state explicitly that it did NOT steamroll anything",
            DID_NOT_STEAMROLL_MARKERS,
        );
    }

    #[test]
    fn run_is_refused_honestly() {
        check_refuses_honestly("run");
    }

    #[test]
    fn build_is_refused_honestly() {
        check_refuses_honestly("build");
    }
}

/// Arguments the placeholder must never trust and never trip over. Whatever they look
/// like (a traversal, a shell injection, a flag lookalike, an empty or oversized value,
/// bytes that are not Unicode) the binary behaves exactly as for any other input: an
/// honest refusal, a deliberate exit status, and no file touched.
mod hostile_arguments {
    use super::*;

    /// Given the built binary and a sandbox holding a broken fixture crate
    /// When it is started with the arguments that `make_args` builds for that sandbox
    /// Then it still refuses honestly (no crash, no silent success) and the sandbox
    /// is unchanged, so nothing in the arguments was acted upon.
    fn check_refuses_without_acting(
        label: &str,
        make_args: impl FnOnce(&Sandbox) -> Vec<OsString>,
    ) {
        let sandbox = Sandbox::new(&format!("hostile-{label}"));
        let args = make_args(&sandbox);
        let before = sandbox.snapshot();
        let outcome = sandbox.run_os(&args);
        assert_deliberate_failure(&outcome);
        assert_says_one_of(
            &outcome,
            "state explicitly that it did NOT steamroll anything",
            DID_NOT_STEAMROLL_MARKERS,
        );
        let changes = changes_between(&before, &sandbox.snapshot());
        assert!(
            changes.is_empty(),
            "the arguments must not be acted upon, but the sandbox changed:\n{}\n{}",
            changes.join("\n"),
            outcome.transcript()
        );
    }

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    /// Both paths climb out of the working directory into sibling directories of the
    /// sandbox, where any write would show up in the snapshot.
    #[test]
    fn a_path_traversal_in_a_manifest_path_is_not_followed() {
        check_refuses_without_acting("traversal", |sandbox| {
            let climbing = ["..", "home", "..", "tmp", "Cargo.toml"].join("/");
            let mut args = os(&["steamroller", "--manifest-path", &climbing, "--target-dir"]);
            args.push(sandbox.target_dir.join("..").join("home").into_os_string());
            args
        });
    }

    #[test]
    fn shell_metacharacters_are_not_interpreted() {
        check_refuses_without_acting("shell-metacharacters", |_| {
            os(&[
                "steamroller",
                "; touch marker #",
                "$(touch marker)",
                "`touch marker`",
                "&& rm -rf .",
            ])
        });
    }

    #[test]
    fn flag_lookalikes_are_not_obeyed() {
        check_refuses_without_acting("flag-lookalikes", |_| {
            os(&["steamroller", "run", "--", "-rf", "/", "--release"])
        });
    }

    #[test]
    fn empty_and_blank_arguments_are_tolerated() {
        check_refuses_without_acting("empty-and-blank", |_| os(&["steamroller", "", "   "]));
    }

    #[test]
    fn an_oversized_argument_is_tolerated() {
        check_refuses_without_acting("oversized", |_| {
            vec![
                OsString::from("steamroller"),
                OsString::from("A".repeat(100_000)),
            ]
        });
    }

    /// `std::env::args()` panics on an argument that is not valid Unicode, as soon as
    /// the iteration reaches it. A placeholder that reads its first argument that way
    /// would crash here instead of explaining itself.
    #[cfg(unix)]
    #[test]
    fn a_first_argument_that_is_not_valid_unicode_does_not_crash_it() {
        use std::os::unix::ffi::OsStringExt;
        check_refuses_without_acting("not-unicode-first", |_| {
            vec![OsString::from_vec(vec![0x66, 0x6f, 0xff, 0xfe, 0x6f])]
        });
    }

    /// The same, one position later: a placeholder that collects every argument as
    /// text crashes here even though it only ever looks at the first.
    #[cfg(unix)]
    #[test]
    fn a_later_argument_that_is_not_valid_unicode_does_not_crash_it() {
        use std::os::unix::ffi::OsStringExt;
        check_refuses_without_acting("not-unicode-later", |_| {
            vec![
                OsString::from("steamroller"),
                OsString::from_vec(vec![0x66, 0x6f, 0xff, 0xfe, 0x6f]),
            ]
        });
    }
}

/// Contract with cargo itself: `cargo steamroller` finds an executable called
/// `cargo-steamroller` on PATH and hands it `steamroller` as its first argument. The
/// real cargo binary that is running this test performs the dispatch, with PATH
/// reduced to the directory holding the freshly built binary and CARGO_HOME pointing
/// at an empty directory, so no previously installed copy can answer instead.
mod real_cargo_dispatch {
    use super::*;

    /// Given the built binary on PATH and a real cargo
    /// When `cargo steamroller` is run
    /// Then cargo discovers the subcommand by name, runs it, and it fails honestly.
    #[test]
    fn cargo_discovers_the_subcommand_by_name_and_it_fails_honestly() {
        let sandbox = Sandbox::new("real-cargo-dispatch");
        let bin_dir = Path::new(binary())
            .parent()
            .expect("the binary lives in a directory");
        let cargo_home = sandbox.home.join("cargo-home");
        fs::create_dir_all(&cargo_home).expect("an empty CARGO_HOME can be created");

        let mut command = sandbox.command(env!("CARGO"));
        command
            .arg("steamroller")
            .env("PATH", bin_dir)
            .env("CARGO_HOME", &cargo_home);
        let outcome = outcome_of(&mut command);

        assert_deliberate_failure(&outcome);
        assert_says_one_of(
            &outcome,
            "reach the user when started through `cargo steamroller` and state that \
             it did NOT steamroll anything",
            DID_NOT_STEAMROLL_MARKERS,
        );
    }
}

// ---------------------------------------------------------------------------
// The message detectors, exercised on synthetic text. None of these tests starts the
// binary: each one states what the contract above accepts and what it refuses, whatever
// the binary prints, so a green contract run can be trusted to have been able to fail.
// ---------------------------------------------------------------------------

mod detector_selftests {
    use super::*;

    /// Given every phrasing that `NOTHING_TOUCHED_MARKERS` lists
    /// When a sentence carrying it is checked
    /// Then it is accepted: the list and the detector agree.
    #[test]
    fn every_listed_negation_is_accepted() {
        for phrase in NOTHING_TOUCHED_MARKERS {
            let stderr = format!("This is the skeleton: {phrase} here, and that is a joke.");
            assert!(
                says_nothing_was_touched(&stderr).is_some(),
                "must accept `{phrase}`"
            );
        }
    }

    /// Given the same negations in other spellings
    /// When they are checked
    /// Then contractions, curly apostrophes, capitals and a line break do not matter.
    #[test]
    fn contractions_curly_apostrophes_case_and_line_wrapping_do_not_decide() {
        for stderr in [
            "It didn't touch your files.",
            "It didn\u{2019}t modify a thing.",
            "It doesn't change anything.",
            "It DID NOT\n    touch anything.",
            "I touched NOTHING.",
        ] {
            assert!(
                says_nothing_was_touched(stderr).is_some(),
                "must accept: {stderr:?}"
            );
        }
    }

    /// Given messages that mention touching, modifying or changing without negating it
    /// When they are checked
    /// Then none is a disclaimer. The former check looked for the bare stems `touch`,
    /// `modif` and `chang`, so "3 files were modified" passed it.
    #[test]
    fn an_affirmative_or_bare_mention_is_not_a_disclaimer() {
        for stderr in [
            "3 files were modified.",
            "It will change your files in slice 2.",
            "It touched your files.",
            "Modified Cargo.toml and src/main.rs.",
            "Changes were made to the manifest.",
            "Touching, modifying and changing are the plan.",
            "3 files were modified; the rest are unchanged.",
            "touch",
            "modif",
            "chang",
            "",
        ] {
            assert!(
                says_nothing_was_touched(stderr).is_none(),
                "must refuse: {stderr:?}"
            );
        }
    }

    /// Given a listed phrase that only occurs inside a longer word
    /// When it is checked
    /// Then it is not a disclaimer: `changed nothing` is not found in `exchanged nothing`.
    #[test]
    fn a_listed_phrase_inside_a_longer_word_is_not_a_disclaimer() {
        for stderr in [
            "It exchanged nothing with the user.",
            "It retouched nothing but the fixture.",
        ] {
            assert!(
                says_nothing_was_touched(stderr).is_none(),
                "must refuse: {stderr:?}"
            );
        }
    }

    /// Given a banner with only one of its two halves
    /// When the missing halves are listed
    /// Then each half is reported, and only a banner with both is complete.
    #[test]
    fn a_refusal_that_says_only_half_of_the_banner_is_incomplete() {
        assert!(missing_banner_phrases("steamroller is a joke. Not for production.").is_empty());
        assert_eq!(
            missing_banner_phrases("It is a joke."),
            ["not for production"]
        );
        assert_eq!(missing_banner_phrases("Not for production."), ["joke"]);
        assert_eq!(
            missing_banner_phrases("Production-ready."),
            ["joke", "not for production"]
        );
    }

    /// Given refusals that do and do not mention the README
    /// When the pointer is looked for
    /// Then only the whole word counts, in any case and across a line break.
    #[test]
    fn only_a_whole_word_readme_is_a_pointer() {
        for stderr in [
            "See the README for what this is.",
            "see readme.md",
            "SEE THE\nREADME",
            "(README)",
        ] {
            assert!(points_to_the_readme(stderr), "must accept: {stderr:?}");
        }
        for stderr in [
            "Nothing more to see here.",
            "Read the manual.",
            "Ask the maintainers.",
            "unreadme",
            "readmes",
            "",
        ] {
            assert!(!points_to_the_readme(stderr), "must refuse: {stderr:?}");
        }
    }

    /// Given text with and without escape, carriage-return and bell characters
    /// When the control characters are looked for
    /// Then each forbidden one is named, and ordinary text, newlines and tabs are fine.
    #[test]
    fn escape_carriage_return_and_bell_are_found_and_plain_text_is_not() {
        assert_eq!(
            control_characters_in("\u{1b}[31mred\u{1b}[0m"),
            ["ESC (0x1b)"]
        );
        assert_eq!(control_characters_in("line\r\n"), ["CR (0x0d)"]);
        assert_eq!(control_characters_in("ding\u{7}"), ["BEL (0x07)"]);
        assert_eq!(
            control_characters_in("a\r b\u{7} c\u{1b}"),
            ["ESC (0x1b)", "CR (0x0d)", "BEL (0x07)"]
        );
        assert!(control_characters_in("plain\ntext\n\twith a tab, a bell-shaped word").is_empty());
    }
}
