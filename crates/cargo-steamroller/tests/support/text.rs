//! Text normalisation and phrase matching.

/// Removes ANSI escape sequences (`ESC [` up to and including the final byte).
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&next) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Collapses every run of whitespace (newlines included) into one space.
pub fn squash_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Canonical form for phrase matching: no colour codes, straight apostrophes, single
/// spaces, lower case. Line wrapping and shouting therefore never decide a verdict.
pub fn phrase_form(text: &str) -> String {
    let straightened = strip_ansi(text).replace(['\u{2019}', '\u{2018}'], "'");
    squash_whitespace(&straightened).to_lowercase()
}

/// The first needle that `haystack` contains, if any.
pub fn first_match<'a>(haystack: &str, needles: &[&'a str]) -> Option<&'a str> {
    needles
        .iter()
        .copied()
        .find(|needle| haystack.contains(needle))
}

/// True when `needle` occurs in `haystack` as whole words: the characters next to the
/// match, if there are any, are not alphanumeric. `changed nothing` is therefore not
/// found inside `exchanged nothing`, nor `not for production` inside `cannot for
/// production`. Both sides are expected in `phrase_form` (or `negation_form`).
pub fn contains_whole_phrase(haystack: &str, needle: &str) -> bool {
    !needle.is_empty()
        && haystack.match_indices(needle).any(|(start, matched)| {
            let before = haystack[..start].chars().next_back();
            let after = haystack[start + matched.len()..].chars().next();
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
        })
}

/// The first needle that `haystack` contains as whole words, if any.
pub fn first_whole_phrase<'a>(haystack: &str, needles: &[&'a str]) -> Option<&'a str> {
    needles
        .iter()
        .copied()
        .find(|needle| contains_whole_phrase(haystack, needle))
}

/// `phrase_form` with the contractions spelled out (`isn't` becomes `is not`, `won't`
/// becomes `will not`, `can't` becomes `cannot`), so that one list of negated phrases
/// covers both spellings.
pub fn negation_form(text: &str) -> String {
    phrase_form(text)
        .replace("won't", "will not")
        .replace("can't", "cannot")
        .replace("shan't", "shall not")
        .replace("n't", " not")
}

/// What the gag banner of AG1 says on every surface: the word `joke` and the phrase
/// `not for production`. Both are required together. Either one alone reads as a
/// different sentence: "not for production" can be a deployment note, and "joke" can
/// sit in a banner that also calls the crate production-ready.
pub const BANNER_PHRASES: [&str; 2] = ["joke", "not for production"];

/// The banner phrases that `text` does not carry. They are compared as whole words after
/// `phrase_form`, so case, colour codes and line wrapping never decide a verdict, and a
/// bare mention of "production" is no substitute for "not for production".
pub fn missing_banner_phrases(text: &str) -> Vec<&'static str> {
    let spoken = phrase_form(text);
    BANNER_PHRASES
        .iter()
        .copied()
        .filter(|phrase| !contains_whole_phrase(&spoken, phrase))
        .collect()
}

/// Standalone upper-case `ALL` tokens that are not quoted as a mention. Each offender
/// is returned with a little surrounding context.
pub fn bare_all_claims(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_alphanumeric() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_alphanumeric() {
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();
        if word != "ALL" {
            continue;
        }
        let before = start.checked_sub(1).map(|p| chars[p]);
        let after = chars.get(i).copied();
        let quoted = matches!(before, Some('"' | '\'' | '`' | '\u{201c}' | '\u{2018}'))
            && matches!(after, Some('"' | '\'' | '`' | '\u{201d}' | '\u{2019}'));
        if !quoted {
            let from = start.saturating_sub(20);
            let to = (i + 20).min(chars.len());
            let context: String = chars[from..to].iter().collect();
            found.push(context.replace('\n', " "));
        }
    }
    found
}

/// Lower-case words of `text`: maximal runs of alphanumerics and apostrophes.
pub fn words(text: &str) -> Vec<String> {
    let straightened = text.replace(['\u{2019}', '\u{2018}'], "'");
    straightened
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Trimmed, non-blank lines of `text`.
pub fn non_blank_lines(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect()
}

/// The bodies of the fenced code blocks (``` or ~~~) of a markdown document.
pub fn fenced_code_blocks(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<Vec<&str>> = None;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            match current.take() {
                Some(body) => blocks.push(body.join("\n")),
                None => current = Some(Vec::new()),
            }
        } else if let Some(body) = current.as_mut() {
            body.push(line);
        }
    }
    if let Some(body) = current {
        blocks.push(body.join("\n"));
    }
    blocks
}

/// The lines of a markdown document that are not part of a fenced code block. The fence
/// lines themselves are dropped, and an unclosed fence runs to the end of the document,
/// as in `fenced_code_blocks`.
fn lines_outside_fences(markdown: &str) -> Vec<&str> {
    let mut kept = Vec::new();
    let mut inside = false;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            inside = !inside;
        } else if !inside {
            kept.push(line);
        }
    }
    kept
}

/// The bodies of the indented code blocks of a markdown document: runs of lines that
/// start with four spaces or a tab, outside fenced blocks, with the indentation removed.
/// Blank lines between two indented lines belong to the block; any other line ends it.
///
/// Deliberately generous: an indented line inside a list item counts as well. A scan that
/// overlooked a code block would pass for the wrong reason, and one that reads a little
/// too much only asks the author to reword.
pub fn indented_code_blocks(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in lines_outside_fences(markdown) {
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with("    ") || line.starts_with('\t') {
            current.push(line.trim_start());
        } else if !current.is_empty() {
            blocks.push(current.join("\n"));
            current.clear();
        }
    }
    if !current.is_empty() {
        blocks.push(current.join("\n"));
    }
    blocks
}

/// The contents of the inline code spans of a markdown document: text between a run of
/// backticks and the next run of exactly the same length within the same paragraph, as
/// CommonMark reads it. Backticks that never close are literal text. Fenced code blocks
/// are not searched (see `fenced_code_blocks`), and a line break inside a span reads as a
/// space.
pub fn inline_code_spans(markdown: &str) -> Vec<String> {
    let mut paragraphs: Vec<String> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in lines_outside_fences(markdown) {
        if line.trim().is_empty() {
            if !current.is_empty() {
                paragraphs.push(current.join(" "));
                current.clear();
            }
        } else {
            current.push(line.trim());
        }
    }
    if !current.is_empty() {
        paragraphs.push(current.join(" "));
    }
    paragraphs
        .iter()
        .flat_map(|paragraph| code_spans_of(paragraph))
        .collect()
}

/// The code spans of one paragraph (see `inline_code_spans`).
fn code_spans_of(paragraph: &str) -> Vec<String> {
    let chars: Vec<char> = paragraph.chars().collect();
    let mut spans = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        if chars[at] != '`' {
            at += 1;
            continue;
        }
        let opened = at;
        while at < chars.len() && chars[at] == '`' {
            at += 1;
        }
        let run = at - opened;
        let mut scan = at;
        let mut closing = None;
        while scan < chars.len() {
            if chars[scan] != '`' {
                scan += 1;
                continue;
            }
            let start = scan;
            while scan < chars.len() && chars[scan] == '`' {
                scan += 1;
            }
            if scan - start == run {
                closing = Some(start);
                break;
            }
        }
        if let Some(start) = closing {
            spans.push(chars[at..start].iter().collect());
            at = start + run;
        }
    }
    spans
}
