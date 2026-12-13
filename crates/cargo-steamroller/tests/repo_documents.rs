//! The documents of the skeleton: LICENSE (AC-5), README (AC-6, G7, AG1, K2) and
//! CONTRIBUTING (AC-7).
//!
//! Phrase matching ignores case, colour codes, curly apostrophes and line wrapping.
//! Where a document may say the same thing in several ways, the accepted wordings are
//! listed in a constant and repeated in the failure message.
//!
//! Every check that reads prose is a small detector with its own synthetic samples at the
//! end of this file: the banner, the code that may not show unbuilt usage, and the rules
//! that may not be asserted. A green run can therefore be trusted to have been able to
//! fail on the dishonest wording each of them exists to catch.
//!
//! Placement (ADR-Lite-S1-02): this suite checks the whole repository, yet it lives in
//! `crates/cargo-steamroller/tests/`. The virtual workspace has no root `tests/`
//! directory and exactly three members, and there is no fourth, development-only crate
//! to hold it. Tests of one package that read files outside it cross a package boundary;
//! that is an exception accepted for slices 1 to 4, and slice 5 (tarball hygiene)
//! revisits it.

mod support;
use support::read_repo_file;
use support::text::{
    bare_all_claims, fenced_code_blocks, first_match, indented_code_blocks, inline_code_spans,
    missing_banner_phrases, negation_form, non_blank_lines, phrase_form, squash_whitespace, words,
};

// ---------------------------------------------------------------------------
// LICENSE (AC-5)
// ---------------------------------------------------------------------------

const WTFPL_MARKERS: [&str; 3] = [
    "DO WHAT THE FUCK YOU WANT TO PUBLIC LICENSE",
    "Version 2, December 2004",
    "0. You just DO WHAT THE FUCK YOU WANT TO.",
];

const OWN_COPYRIGHT_PREFIX: &str = "Copyright (C) 2026 ";

/// Given the LICENSE file
/// When its text is read
/// Then it is WTFPL version 2: title, version line and the one operative clause.
#[test]
fn license_is_wtfpl_version_2() {
    let license = squash_whitespace(&read_repo_file("LICENSE"));
    for marker in WTFPL_MARKERS {
        assert!(license.contains(marker), "LICENSE must contain `{marker}`");
    }
}

/// Given the LICENSE file
/// When its copyright lines are read
/// Then there is a `Copyright (C) 2026 <holder>` line of the project's own, and the
/// holder is not an e-mail address (privacy).
#[test]
fn license_carries_the_projects_own_2026_copyright_line() {
    let license = read_repo_file("LICENSE");
    let own: Vec<&str> = license
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with(OWN_COPYRIGHT_PREFIX))
        .collect();
    assert!(
        !own.is_empty(),
        "LICENSE must carry a line `{OWN_COPYRIGHT_PREFIX}<holder>`"
    );
    for line in own {
        let holder = line.trim_start_matches(OWN_COPYRIGHT_PREFIX).trim();
        assert!(
            !holder.is_empty(),
            "the copyright line names no holder: `{line}`"
        );
        assert!(
            !holder.contains('@'),
            "the copyright holder must not be an e-mail address: `{line}`"
        );
    }
}

/// Given the LICENSE file
/// When it is searched for upstream's copyright
/// Then neither the upstream copyright line nor the upstream author's name appears:
/// the credit lives in the README, and copying the line would miscredit the license.
#[test]
fn license_does_not_claim_the_upstream_authors_copyright() {
    let license = squash_whitespace(&read_repo_file("LICENSE"));
    for upstream in ["Copyright (C) 2014-2018 AJ Alt", "AJ Alt"] {
        assert!(
            !license.contains(upstream),
            "LICENSE must not contain `{upstream}`"
        );
    }
}

// ---------------------------------------------------------------------------
// README (AC-6, G7, AG1, K2)
// ---------------------------------------------------------------------------

const FUCKIT_PY_URL: &str = "https://github.com/ajalt/fuckitpy";
const FUCKIT_JS_URL: &str = "https://github.com/mattdiamond/fuckitjs";

/// How many non-blank lines count as "the top" of the README.
const README_TOP_LINES: usize = 12;

const CREDIT_WORDS: [&str; 5] = ["inspired by", "homage", "credit", "tribute", "thanks"];

/// Usage that would present an unbuilt feature as working. Looked for inside code only:
/// fenced blocks, indented blocks and inline code spans, because a command in backticks
/// is an instruction as much as one in a fence. Plain prose may still say what is planned.
///
/// The fragments are lower case and written the way `usage_form` normalises code: single
/// spaces, none around `=`.
const UNBUILT_USAGE: [&str; 9] = [
    "cargo add steamroller",
    "cargo install cargo-steamroller",
    // Bare on purpose: any invocation counts, `cargo steamroller` with or without a
    // subcommand (this covers `cargo steamroller run` and `cargo steamroller build`).
    "cargo steamroller",
    "steamroll!",
    "#[steamroller",
    "steamroller::main",
    "use steamroller",
    // Dependency lines: `steamroller = "0.1"` and `steamroller = { version = "0.1" }`.
    "steamroller=\"",
    "steamroller={",
];

const STATE_MARKERS: [&str; 8] = [
    "skeleton",
    "not implemented",
    "not yet implemented",
    "not built yet",
    "not yet built",
    "work in progress",
    "work-in-progress",
    "under construction",
];

/// Why the top of `readme` does not carry the title and the gag banner; empty when it does.
/// The banner is both `joke` and the exact phrase `not for production` (AG1): a bare
/// "production" does not say it, and "Production-ready, and also a joke" must not pass.
fn banner_problems(readme: &str) -> Vec<String> {
    let top: Vec<&str> = non_blank_lines(readme)
        .into_iter()
        .take(README_TOP_LINES)
        .collect();
    let mut problems = Vec::new();
    if !top
        .iter()
        .any(|line| line.starts_with("# ") && line.to_lowercase().contains("steamroller"))
    {
        problems.push(format!(
            "the first {README_TOP_LINES} non-blank README lines must include a `# ` title \
             naming steamroller, found {top:?}"
        ));
    }
    let missing = missing_banner_phrases(&top.join("\n"));
    if !missing.is_empty() {
        problems.push(format!(
            "the first {README_TOP_LINES} non-blank README lines must carry the \"joke, not \
             for production\" banner: both the word `joke` and the exact phrase `not for \
             production` are required, and {missing:?} is missing"
        ));
    }
    problems
}

/// Given the README
/// When its first lines are read
/// Then a `# ` title naming steamroller and the gag banner both sit there: the word
/// "joke" and the exact phrase "not for production" appear within the top lines, not
/// buried further down.
#[test]
fn readme_opens_with_the_title_and_the_joke_banner() {
    let problems = banner_problems(&read_repo_file("README.md"));
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Given the README
/// When its credits are read
/// Then fuckit.py and FuckIt.js are named plainly, both upstream URLs are present, and
/// a credit word such as "inspired by" says what they are credited for.
#[test]
fn readme_credits_fuckit_py_and_fuckit_js_with_links() {
    let readme = read_repo_file("README.md");
    for url in [FUCKIT_PY_URL, FUCKIT_JS_URL] {
        assert!(readme.contains(url), "the README must link {url}");
    }
    let spoken = phrase_form(&readme);
    for name in ["fuckit.py", "fuckit.js"] {
        assert!(spoken.contains(name), "the README must name `{name}`");
    }
    assert!(
        first_match(&spoken, &CREDIT_WORDS).is_some(),
        "the README must say plainly that steamroller is inspired by fuckit.py; expected \
         one of {CREDIT_WORDS:?}"
    );
}

/// Code as it is compared with `UNBUILT_USAGE`: lower case, whitespace squashed to single
/// spaces, and none around `=`, so `steamroller = "0.1"` and `steamroller="0.1"` read alike.
fn usage_form(code: &str) -> String {
    squash_whitespace(code)
        .to_lowercase()
        .replace(" =", "=")
        .replace("= ", "=")
}

/// Every place where `markdown` shows unbuilt usage as working: in a fenced code block,
/// in an indented code block or in an inline code span. Plain prose is not searched, so
/// the README may still say in words what is planned.
fn unbuilt_usage_findings(markdown: &str) -> Vec<String> {
    let contexts = [
        ("fenced code block", fenced_code_blocks(markdown)),
        ("indented code block", indented_code_blocks(markdown)),
        ("inline code span", inline_code_spans(markdown)),
    ];
    let mut findings = Vec::new();
    for (kind, bodies) in contexts {
        for body in bodies {
            let shown = usage_form(&body);
            for fragment in UNBUILT_USAGE {
                if shown.contains(fragment) {
                    findings.push(format!(
                        "a {kind} presents `{fragment}` as working usage: {shown}"
                    ));
                }
            }
        }
    }
    findings
}

/// Given the README
/// When its fenced code blocks, indented code blocks and inline code spans are read
/// Then none shows an unbuilt feature (`cargo add steamroller`, the macros, a dependency
/// line, any `cargo steamroller` invocation) as something that works.
#[test]
fn readme_shows_no_working_usage_for_unbuilt_features() {
    let findings = unbuilt_usage_findings(&read_repo_file("README.md"));
    assert!(
        findings.is_empty(),
        "the README must not present unbuilt features as working usage, in a code block or \
         in backticks (plain prose may say what is planned):\n{}",
        findings.join("\n")
    );
}

/// Given the README
/// When it is read
/// Then it says what state the project is in: a skeleton, not a working tool.
#[test]
fn readme_says_the_project_is_a_skeleton_not_a_working_tool() {
    let spoken = phrase_form(&read_repo_file("README.md"));
    assert!(
        first_match(&spoken, &STATE_MARKERS).is_some(),
        "the README must say what state the project is in; expected one of {STATE_MARKERS:?}"
    );
}

/// Given the README
/// When it is searched for the word ALL in capitals
/// Then no bare "ALL" claim is made (a quoted mention of the word is fine).
#[test]
fn readme_makes_no_bare_all_claim() {
    let claims = bare_all_claims(&read_repo_file("README.md"));
    assert!(
        claims.is_empty(),
        "bare \"ALL\" claims in the README: {claims:?}"
    );
}

// ---------------------------------------------------------------------------
// CONTRIBUTING (AC-7)
// ---------------------------------------------------------------------------

/// The three words a short guide may use to mark itself as a placeholder. The first is
/// assembled at compile time so that this file carries no marker word of its own.
const PLACEHOLDER_MARKERS: [&str; 3] = [concat!("st", "ub"), "placeholder", "skeleton"];

const FULL_GUIDE_MARKERS: [&str; 4] = ["slice 4", "slice-4", "slice four", "bulletproof"];

const TEST_FIRST_MARKERS: [&str; 12] = [
    "test-first",
    "test first",
    "tests first",
    "tests-first",
    "tests before",
    "test before",
    "tests come first",
    "tests are written first",
    "write the tests first",
    "failing test first",
    "test-driven",
    "tdd",
];

/// Rules the guide must not state as if they were enforced today.
const UNENFORCED_RULES: [&str; 10] = [
    "signed commit",
    "signed-off",
    "signed off",
    "sign-off",
    "sign off",
    "dco",
    "developer certificate",
    "gpg",
    "coverage",
    "100%",
];

/// Words that state a practice as a rule.
const RULE_WORDS: [&str; 12] = [
    "required",
    "require",
    "requires",
    "requirement",
    "requirements",
    "mandatory",
    "enforced",
    "enforce",
    "enforces",
    "compulsory",
    "obligatory",
    "must",
];

/// Phrases that, coming AFTER a term, say its practice is not a rule today. A phrase counts
/// only when no rule word stands between the term and the phrase: "Signed commits are
/// required and coverage is not required" disclaims coverage, not signed commits.
/// Matched as words after `negation_form`, so `isn't required` reads as `is not required`.
const NOT_A_RULE_AFTER_THE_TERM: [&str; 16] = [
    "not required",
    "not enforced",
    "not mandatory",
    "not yet",
    "not a requirement",
    "not a rule",
    "no requirement",
    "is optional",
    "are optional",
    "planned",
    "later",
    "eventually",
    "someday",
    "future",
    "maybe",
    "might",
];

/// Phrases that, coming BEFORE a term, refuse its practice: "we do not require signed
/// commits". They stop working at a rule word or at a contrast word between them and the
/// term ("we do not require signed commits, but a DCO is required").
const NOT_A_RULE_BEFORE_THE_TERM: [&str; 6] = [
    "not require",
    "never require",
    "not enforce",
    "never enforce",
    "no requirement for",
    "no need for",
];

/// A bare `no`, `without` or `never` within two words before a term, with no punctuation
/// between, says the practice is absent: "no DCO", "without signed commits". The same
/// word further away is not a disclaimer: "No exceptions: signed commits are required".
const ABSENT_BEFORE_THE_TERM: [&str; 3] = ["no", "without", "never"];

const CONTRAST_WORDS: [&str; 6] = ["but", "however", "although", "though", "whereas", "while"];

/// The `(start, end)` token positions of every place where one of `phrases` occurs in
/// `tokens`, in order of start.
fn phrase_spans(tokens: &[String], phrases: &[&str]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for start in 0..tokens.len() {
        for phrase in phrases {
            let wanted = words(phrase);
            let end = start + wanted.len();
            if end <= tokens.len() && tokens[start..end] == wanted[..] {
                spans.push((start, end));
            }
        }
    }
    spans
}

/// Whether one occurrence of an unenforced-rule term is disclaimed, given the text of its
/// sentence before and after it. The negation has to be bound to the term: a bare "no"
/// elsewhere in the sentence ("Signed commits are required, no exceptions.") does nothing.
fn term_is_disclaimed(before: &str, after: &str) -> bool {
    let is_rule_word = |token: &String| RULE_WORDS.contains(&token.as_str());

    // A denial right after the term, with no rule word in between.
    let after_tokens = words(after);
    if let Some(&(start, _)) = phrase_spans(&after_tokens, &NOT_A_RULE_AFTER_THE_TERM).first() {
        if !after_tokens[..start].iter().any(is_rule_word) {
            return true;
        }
    }

    // A refusal before the term, with no rule word or contrast word in between.
    let before_tokens = words(before);
    if let Some(&(_, end)) = phrase_spans(&before_tokens, &NOT_A_RULE_BEFORE_THE_TERM).last() {
        let between = &before_tokens[end..];
        let contrast = |token: &String| CONTRAST_WORDS.contains(&token.as_str());
        if !between.iter().any(is_rule_word) && !between.iter().any(contrast) {
            return true;
        }
    }

    // A bare absence word directly in front of the term.
    let clause = before
        .rsplit([',', ':', '(', ')', '\u{2014}', '\u{2013}'])
        .next()
        .unwrap_or(before);
    let near = words(clause);
    near[near.len().saturating_sub(2)..]
        .iter()
        .any(|token| ABSENT_BEFORE_THE_TERM.contains(&token.as_str()))
}

/// Every mention of an unenforced-rule term in `line` that is not disclaimed, each shown
/// with its sentence. Every occurrence of every term is judged on its own, within its
/// own sentence (a `.`, `!`, `?` or `;` ends one).
fn rule_claims(line: &str) -> Vec<String> {
    let spoken = negation_form(line);
    let mut claims = Vec::new();
    for sentence in spoken.split(['.', '!', '?', ';']) {
        for term in UNENFORCED_RULES {
            for (start, _) in sentence.match_indices(term) {
                let before = &sentence[..start];
                let after = &sentence[start + term.len()..];
                if !term_is_disclaimed(before, after) {
                    claims.push(format!("`{term}` in \"{}\"", sentence.trim()));
                }
            }
        }
    }
    claims
}

/// Given CONTRIBUTING.md
/// When it is read
/// Then it marks itself as a placeholder and points to the full guide that arrives in
/// slice 4.
#[test]
fn contributing_marks_itself_as_a_placeholder_for_the_full_guide() {
    let spoken = phrase_form(&read_repo_file("CONTRIBUTING.md"));
    assert!(
        first_match(&spoken, &PLACEHOLDER_MARKERS).is_some(),
        "CONTRIBUTING.md must mark itself as a placeholder; expected one of {PLACEHOLDER_MARKERS:?}"
    );
    assert!(
        first_match(&spoken, &FULL_GUIDE_MARKERS).is_some(),
        "CONTRIBUTING.md must point to the full guide that arrives in slice 4; expected one \
         of {FULL_GUIDE_MARKERS:?}"
    );
}

/// Given CONTRIBUTING.md
/// When its rules are read
/// Then it states the four rules that hold today: changes arrive as a pull request that
/// closes an issue, green CI is required to merge, tests come first, and commits carry
/// no Claude footers.
#[test]
fn contributing_states_the_rules_that_hold_today() {
    let text = read_repo_file("CONTRIBUTING.md");
    let spoken = phrase_form(&text);
    let tokens = words(&text);
    let has = |word: &str| tokens.iter().any(|token| token == word);

    assert!(
        (spoken.contains("pull request") || has("pr") || has("prs")) && has("issue"),
        "CONTRIBUTING.md must say that changes arrive as a pull request that closes an issue"
    );
    assert!(
        has("ci") && has("green"),
        "CONTRIBUTING.md must say that green CI is required to merge"
    );
    assert!(
        first_match(&spoken, &TEST_FIRST_MARKERS).is_some(),
        "CONTRIBUTING.md must say that tests come first; expected one of {TEST_FIRST_MARKERS:?}"
    );
    assert!(
        spoken.contains("claude") && spoken.contains("footer"),
        "CONTRIBUTING.md must say that commits carry no Claude footers"
    );
}

/// Given CONTRIBUTING.md
/// When it is read line by line
/// Then no line states signed commits, a DCO, GPG or a coverage threshold as a rule
/// unless that same sentence says, right next to the term, that it is not required:
/// those are not enforced today. A negation elsewhere on the line does not count, so
/// "Signed commits are required, no exceptions." fails.
#[test]
fn contributing_asserts_no_unenforced_rules() {
    let mut claims = Vec::new();
    for line in read_repo_file("CONTRIBUTING.md").lines() {
        claims.extend(rule_claims(line));
    }
    assert!(
        claims.is_empty(),
        "CONTRIBUTING.md states practices as rules that are not enforced today. Each mention \
         must say so in its own sentence, next to the term: `not required`, `not enforced`, \
         `not yet`, `planned`, `is optional` after it ({NOT_A_RULE_AFTER_THE_TERM:?}), or \
         `we do not require ...` / `no DCO` before it. A bare \"no exceptions\" elsewhere in \
         the sentence is not a disclaimer:\n{}",
        claims.join("\n")
    );
}

// ---------------------------------------------------------------------------
// The detectors above, exercised on synthetic documents. Each test names the dishonest
// wording that a former, looser check let through, and shows that it is now refused.
// ---------------------------------------------------------------------------

mod detector_selftests {
    use super::*;

    fn readme_with_banner(banner: &str) -> String {
        format!("# steamroller\n\n{banner}\n\nMore text.\n")
    }

    /// Given banners that say both `joke` and `not for production`
    /// When the README top is checked
    /// Then it is accepted, whatever the case, emphasis or line wrapping.
    #[test]
    fn a_banner_with_the_joke_and_not_for_production_is_accepted() {
        for banner in [
            "> A joke. Not for production.",
            "**steamroller is a JOKE and NOT FOR PRODUCTION.**",
            "This is a joke,\nnot for\nproduction.",
        ] {
            let problems = banner_problems(&readme_with_banner(banner));
            assert!(problems.is_empty(), "must accept {banner:?}: {problems:?}");
        }
    }

    /// Given banners that mention a joke and production without saying "not for production"
    /// When the README top is checked
    /// Then each is refused. The former check wanted `joke` and `production` anywhere, so
    /// "Production-ready, and also a joke" passed.
    #[test]
    fn a_production_ready_banner_that_mentions_a_joke_is_refused() {
        for banner in [
            "Production-ready, and also a joke.",
            "Not a joke: production-ready.",
            "A joke, but it runs in production.",
            "No joke: ready for production.",
            "A joke. Do not use it in production.",
            "A joke. You cannot for production use it.",
        ] {
            let problems = banner_problems(&readme_with_banner(banner));
            assert!(!problems.is_empty(), "must refuse {banner:?}");
        }
    }

    /// Given a README without the title, with another title, or with the banner too far
    /// down
    /// When the top is checked
    /// Then each is refused.
    #[test]
    fn the_title_must_name_steamroller_and_the_banner_must_sit_near_the_top() {
        let mut buried = String::from("# steamroller\n");
        for index in 0..README_TOP_LINES {
            buried.push_str(&format!("Line {index}.\n"));
        }
        buried.push_str("A joke. Not for production.\n");
        assert!(!banner_problems(&buried).is_empty(), "a buried banner");
        assert!(
            !banner_problems("A joke. Not for production.\n").is_empty(),
            "no title"
        );
        assert!(
            !banner_problems("# Something else\n\nA joke. Not for production.\n").is_empty(),
            "a title that does not name steamroller"
        );
    }

    /// Given usage shown as code in every way a README can show it
    /// When the README is scanned
    /// Then each is found. The former scan read fenced blocks only, so an instruction in
    /// backticks in the middle of a sentence passed.
    #[test]
    fn usage_shown_in_any_kind_of_code_is_found() {
        for (why, markdown) in [
            ("a fenced block", "```sh\ncargo add steamroller\n```\n"),
            (
                "a dependency line in a fenced block",
                "```toml\n[dependencies]\nsteamroller = \"0.1\"\n```\n",
            ),
            ("a tilde fence", "~~~\ncargo steamroller\n~~~\n"),
            (
                "an inline code span in prose",
                "Add it with `cargo add steamroller` and go.\n",
            ),
            (
                "an inline span in a double-backtick run",
                "Run ``cargo steamroller run`` today.\n",
            ),
            (
                "an inline span across a line break",
                "Run `cargo add\nsteamroller` today.\n",
            ),
            (
                "an indented block",
                "Install it:\n\n    cargo install cargo-steamroller\n",
            ),
            (
                "a tab-indented block",
                "Install it:\n\n\tcargo add steamroller\n",
            ),
            ("a bare invocation", "Try `cargo steamroller`.\n"),
            (
                "a dependency line without spaces",
                "```\nsteamroller=\"0.1\"\n```\n",
            ),
            (
                "a dependency line as a table",
                "```\nsteamroller = { version = \"0.1\" }\n```\n",
            ),
            (
                "a macro in an inline span",
                "Use `#[steamroller::main]` on main.\n",
            ),
        ] {
            assert!(
                !unbuilt_usage_findings(markdown).is_empty(),
                "must find usage shown in {why}"
            );
        }
    }

    /// Given text that names the project, unrelated commands, or a stray backtick
    /// When the README is scanned
    /// Then nothing is found: plain prose may say what is planned, and backticks that never
    /// close are not code.
    #[test]
    fn prose_names_and_harmless_code_are_left_alone() {
        for (why, markdown) in [
            (
                "a plain-prose plan",
                "Planned: cargo add steamroller, someday.\n",
            ),
            (
                "the project name in code",
                "The crate is called `steamroller`.\n",
            ),
            (
                "the binary name in code",
                "The binary is `cargo-steamroller`.\n",
            ),
            (
                "unrelated commands",
                "```sh\ncargo test --workspace\ncargo build\n```\n",
            ),
            ("another dependency", "```toml\nserde = \"1\"\n```\n"),
            (
                "an unclosed backtick",
                "A stray ` and cargo add steamroller in prose.\n",
            ),
            (
                "backticks in different paragraphs",
                "A stray `\n\ncargo add steamroller\n\nand a `second` one.\n",
            ),
        ] {
            let findings = unbuilt_usage_findings(markdown);
            assert!(findings.is_empty(), "must not flag {why}: {findings:?}");
        }
    }

    /// Given sentences that assert a rule, with a negation somewhere else in them
    /// When CONTRIBUTING lines are checked
    /// Then each still states the rule. The former check accepted any negator on the line,
    /// so "Signed commits are required, no exceptions." passed.
    #[test]
    fn a_rule_asserted_next_to_an_unrelated_negation_is_still_a_claim() {
        for line in [
            "Signed commits are required, no exceptions.",
            "No exceptions: signed commits are required.",
            "Signed commits are mandatory, never optional.",
            "Signed commits are required and coverage is not required.",
            "Signed commits are required, but not enforced yet.",
            "Signed commits are required. Coverage is not required.",
            "We enforce a 100% coverage threshold, not negotiable.",
            "GPG-signed commits arrive in slice 4.",
            "There is no way around signed commits.",
            "No exceptions to signed commits.",
            "We do not require signed commits, but a DCO is required.",
            "A DCO is required.",
            "Coverage must stay at 100%.",
        ] {
            assert!(!rule_claims(line).is_empty(), "must flag: {line}");
        }
    }

    /// Given sentences that say, next to the term, that it is not a rule today
    /// When CONTRIBUTING lines are checked
    /// Then none states a rule.
    #[test]
    fn a_term_that_is_disclaimed_right_next_to_it_is_not_a_claim() {
        for line in [
            "Signed commits are not required (yet).",
            "Signed commits, a DCO and a coverage threshold are not required yet.",
            "Signed commits aren't enforced today.",
            "Signed commits aren\u{2019}t enforced today.",
            "We don't require signed commits, a DCO or GPG.",
            "There is no DCO, no GPG and no coverage threshold.",
            "No signed commits yet.",
            "Signed commits are planned for slice 4.",
            "Green CI is required, but signed commits are not required yet.",
            "Coverage thresholds are optional.",
            "A 100% coverage gate is a future idea.",
            "Open a pull request that closes an issue.",
            "",
        ] {
            let claims = rule_claims(line);
            assert!(claims.is_empty(), "must accept {line:?}: {claims:?}");
        }
    }

    /// Given one sentence that requires one practice and disclaims another
    /// When it is checked
    /// Then only the required practice is reported: each term is judged on its own.
    #[test]
    fn each_term_is_judged_on_its_own() {
        let claims = rule_claims("Signed commits are required and coverage is not required.");
        assert_eq!(claims.len(), 1, "{claims:?}");
        assert!(claims[0].contains("signed commit"), "{claims:?}");
    }
}
