//! Privacy and commit-message hygiene (AC-9): the checkout carries no private path, and
//! no commit message carries a Claude footer.
//!
//! The needles are assembled from fragments so that this file does not itself contain
//! what it searches for. The detectors are exercised on synthetic samples below, so a
//! green scan can be trusted to have been able to fail. That includes the guard that
//! refuses to scan a shallow checkout: a history of one commit has nothing to find.
//!
//! Placement (ADR-Lite-S1-02): this suite checks the whole repository, yet it lives in
//! `crates/cargo-steamroller/tests/`. The virtual workspace has no root `tests/`
//! directory and exactly three members, and there is no fourth, development-only crate
//! to hold it. Tests of one package that read files outside it cross a package boundary;
//! that is an exception accepted for slices 1 to 4, and slice 5 (tarball hygiene)
//! revisits it.

use std::fs;
use std::process::Command;

mod support;
use support::{repo_root, walk_files};

const HOME_PREFIX: &str = concat!("/ho", "me/");
const MAC_USERS_PREFIX: &str = concat!("/Us", "ers/");
const WINDOWS_BACKSLASH_PREFIX: &str = concat!(":\\Us", "ers\\");
const WINDOWS_SLASH_PREFIX: &str = concat!(":/Us", "ers/");
const ROOT_HOME_PREFIX: &str = concat!("/ro", "ot/");

/// Account names that are placeholders or shared system accounts, not people.
const GENERIC_ACCOUNTS: [&str; 10] = [
    "user", "username", "you", "yourname", "name", "me", "runner", "example", "someone", "shared",
];

/// Files above this size are not text worth scanning.
const MAX_SCANNED_BYTES: usize = 2_000_000;

fn is_account_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')
}

/// Private-looking paths in `text`: a home-directory prefix followed by an account name
/// that is not a generic placeholder, or the superuser's directory used as a value.
fn private_path_findings(text: &str) -> Vec<String> {
    let mut findings = Vec::new();
    for prefix in [
        HOME_PREFIX,
        MAC_USERS_PREFIX,
        WINDOWS_BACKSLASH_PREFIX,
        WINDOWS_SLASH_PREFIX,
    ] {
        for (index, _) in text.match_indices(prefix) {
            let account: String = text[index + prefix.len()..]
                .chars()
                .take_while(|c| is_account_char(*c))
                .collect();
            // `.` and `..` are path components, not accounts.
            let names_an_account = account.chars().any(|c| c.is_ascii_alphanumeric());
            if !names_an_account || GENERIC_ACCOUNTS.contains(&account.to_lowercase().as_str()) {
                continue;
            }
            findings.push(format!("{prefix}{account}"));
        }
    }
    for (index, _) in text.match_indices(ROOT_HOME_PREFIX) {
        let before = text[..index].chars().next_back();
        let after = text[index + ROOT_HOME_PREFIX.len()..].chars().next();
        let value_position = before.is_none_or(|c| {
            c.is_whitespace() || matches!(c, '"' | '\'' | '=' | '(' | ':' | ',' | '`')
        });
        let names_something =
            after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
        if value_position && names_something {
            findings.push(format!("{ROOT_HOME_PREFIX}..."));
        }
    }
    findings
}

/// Trailer and link fragments, assembled so that this file does not itself contain the
/// signatures it detects.
const CO_AUTHOR_TRAILER: &str = concat!("co-authored", "-by:");
const SESSION_TRAILER: &str = concat!("claude", "-session:");
const SESSION_LINK_HOST: &str = concat!("claude", ".ai/code");

/// The kinds of Claude footer found in one commit message.
fn claude_footer_findings(message: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    for line in message.to_lowercase().lines() {
        if line.contains(CO_AUTHOR_TRAILER)
            && (line.contains("claude") || line.contains("anthropic"))
        {
            found.push("co-author trailer naming Claude");
        }
        if line.contains(SESSION_TRAILER) {
            found.push("session trailer");
        }
        if line.contains("generated with") && line.contains("claude") {
            found.push("\"generated with\" line naming Claude");
        }
        if line.contains(SESSION_LINK_HOST) {
            found.push("Claude session link");
        }
    }
    if message.contains('\u{1F916}') {
        found.push("robot signature");
    }
    found
}

/// Given every text file in the checkout (build output and git internals excluded)
/// When it is scanned for home-directory paths of real accounts
/// Then none is found.
#[test]
fn no_file_in_the_checkout_leaks_a_private_path() {
    let root = repo_root();
    let mut leaks = Vec::new();
    for path in walk_files(&root, &[".git", "target", ".steamroller-scratch"]) {
        let Ok(bytes) = fs::read(&path) else { continue };
        if bytes.len() > MAX_SCANNED_BYTES {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let shown = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .display()
            .to_string();
        for (number, line) in text.lines().enumerate() {
            for finding in private_path_findings(line) {
                leaks.push(format!("{shown}:{}: {finding}", number + 1));
            }
        }
    }
    assert!(
        leaks.is_empty(),
        "private paths must not be committed:\n{}",
        leaks.join("\n")
    );
}

/// Given synthetic text
/// When the path detector runs
/// Then it flags real-looking home directories on every platform and the superuser's
/// directory used as a value, and it spares placeholders, relative paths and bare names.
#[test]
fn path_detector_flags_private_homes_and_spares_generic_placeholders() {
    let private = [
        format!("{HOME_PREFIX}alice/project"),
        format!("see {MAC_USERS_PREFIX}bob/src"),
        format!("C{WINDOWS_BACKSLASH_PREFIX}carol\\repo"),
        format!("D{WINDOWS_SLASH_PREFIX}dave/repo"),
        format!("path = \"{ROOT_HOME_PREFIX}.cargo\""),
    ];
    for sample in &private {
        assert!(
            !private_path_findings(sample).is_empty(),
            "the detector missed a private path in `{sample}`"
        );
    }
    let harmless = [
        format!("{HOME_PREFIX}user/project"),
        format!("{HOME_PREFIX}<name>/project"),
        format!("{HOME_PREFIX}runner/work"),
        format!("{MAC_USERS_PREFIX}Shared/data"),
        "crates/root/src/lib.rs".to_owned(),
        ["..", "home", "..", "tmp", "Cargo.toml"].join("/"),
        format!("cd {ROOT_HOME_PREFIX}"),
        "plain prose about the root of the workspace".to_owned(),
    ];
    for sample in &harmless {
        assert!(
            private_path_findings(sample).is_empty(),
            "the detector flagged a harmless text: `{sample}`"
        );
    }
}

/// Whether the history that `git log` will show is the whole history, given what
/// `git rev-parse --is-shallow-repository` answered (its exit status and standard output).
///
/// A shallow checkout, which is what GitHub Actions makes by default (`fetch-depth: 1`),
/// shows only the newest commit. A Claude footer in an older commit of the same pull
/// request would then go unseen and the scan would pass for the wrong reason. Only a plain
/// `false` from a git that succeeded counts as a complete history; `true`, an unknown
/// answer and a failure to ask are all errors, with the reason.
fn complete_history_problem(exit_ok: bool, stdout: &str) -> Option<String> {
    match (exit_ok, stdout.trim()) {
        (true, "false") => None,
        (true, "true") => Some(
            "the checkout is shallow, so older commit messages cannot be inspected and a \
             footer in one of them would go unseen. Fetch the full history: set \
             `fetch-depth: 0` on the checkout step (actions/checkout fetches a single commit \
             by default), or run `git fetch --unshallow`"
                .to_owned(),
        ),
        (true, other) => Some(format!(
            "`git rev-parse --is-shallow-repository` printed `{other}` instead of `true` or \
             `false`, so it cannot be established that the whole history is present"
        )),
        (false, _) => Some(
            "`git rev-parse --is-shallow-repository` failed (it needs git 2.15 or newer), so \
             it cannot be established that the whole history is present"
                .to_owned(),
        ),
    }
}

/// Given the commit history of every ref
/// When each message is scanned for Claude footers
/// Then none carries a co-author trailer naming Claude, a session trailer, a
/// "generated with" line, a robot signature or a session link.
///
/// A checkout without git metadata has no history to inspect; that case is reported on
/// stderr and passes. A checkout with git metadata but no usable git fails, and so does a
/// shallow checkout: the scan would see one commit and pass for the wrong reason.
#[test]
fn no_commit_message_in_the_history_carries_a_claude_footer() {
    let root = repo_root();
    if !root.join(".git").exists() {
        eprintln!("no git metadata in the checkout: commit messages cannot be inspected here");
        return;
    }
    let shallow = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["rev-parse", "--is-shallow-repository"])
        .output()
        .expect("git must be installed to inspect the commit history");
    if let Some(problem) = complete_history_problem(
        shallow.status.success(),
        &String::from_utf8_lossy(&shallow.stdout),
    ) {
        panic!("the commit history cannot be inspected completely: {problem}");
    }
    let output = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["log", "--all", "--format=%H%n%B%x00"])
        .output()
        .expect("git must be installed to inspect the commit history");
    assert!(
        output.status.success(),
        "git log failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let history = String::from_utf8_lossy(&output.stdout);
    let mut offences = Vec::new();
    for record in history
        .split('\0')
        .filter(|record| !record.trim().is_empty())
    {
        let (sha, message) = record
            .trim()
            .split_once('\n')
            .unwrap_or((record.trim(), ""));
        for finding in claude_footer_findings(message) {
            offences.push(format!("commit {sha}: {finding}"));
        }
    }
    assert!(
        offences.is_empty(),
        "commit messages must carry no Claude footer:\n{}",
        offences.join("\n")
    );
}

/// Given synthetic commit messages
/// When the footer detector runs
/// Then every forbidden signature is flagged and an ordinary message is not.
#[test]
fn footer_detector_flags_every_forbidden_signature() {
    let forbidden = [
        format!("feat: x\n\n{CO_AUTHOR_TRAILER} Claude Sonnet <noreply@anthropic.com>"),
        format!("feat: x\n\n{CO_AUTHOR_TRAILER} claude <someone@example.org>"),
        format!("feat: x\n\n{SESSION_TRAILER} https://example.org/s/1"),
        "feat: x\n\nGenerated with [Claude Code](https://example.org)".to_owned(),
        format!("feat: x\n\nsee https://{SESSION_LINK_HOST}/session_abc"),
        "feat: x \u{1F916}".to_owned(),
    ];
    for message in &forbidden {
        assert!(
            !claude_footer_findings(message).is_empty(),
            "the detector missed a footer in `{message}`"
        );
    }
    let ordinary = [
        "feat: add the workspace skeleton\n\nCloses #1".to_owned(),
        "docs: explain why the claude-sonnet joke is not a footer".to_owned(),
        format!("chore: thanks to {CO_AUTHOR_TRAILER} Alice <alice@example.org>"),
    ];
    for message in &ordinary {
        assert!(
            claude_footer_findings(message).is_empty(),
            "the detector flagged an ordinary message: `{message}`"
        );
    }
}

/// Given what git answers to `git rev-parse --is-shallow-repository`
/// When the answer is judged
/// Then only a plain `false` from a successful git is a complete history; a shallow
/// checkout is refused with the instruction to fetch the whole history, and so is an
/// answer that cannot be trusted.
#[test]
fn shallow_checkout_detector_refuses_a_shallow_history_and_accepts_a_complete_one() {
    for answer in ["false", "false\n", " false \n"] {
        assert_eq!(
            complete_history_problem(true, answer),
            None,
            "a complete history must be accepted: {answer:?}"
        );
    }
    for answer in ["true", "true\n", " true \n"] {
        let problem = complete_history_problem(true, answer)
            .unwrap_or_else(|| panic!("a shallow checkout must be refused: {answer:?}"));
        assert!(
            problem.contains("fetch-depth: 0"),
            "the refusal must name the remedy: {problem}"
        );
    }
    for (exit_ok, answer) in [
        (true, ""),
        (true, "maybe"),
        (true, "TRUE"),
        (true, "--is-shallow-repository"),
        (false, ""),
        (false, "false"),
        (false, "true"),
    ] {
        assert!(
            complete_history_problem(exit_ok, answer).is_some(),
            "an answer that cannot be trusted must be refused: ok={exit_ok} {answer:?}"
        );
    }
}
