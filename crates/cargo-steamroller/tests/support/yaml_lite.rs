//! Line-oriented helpers for the one GitHub workflow file. No YAML parsing: the checks
//! only need keys, indentation, `uses:` references and shell command lines.

use std::collections::BTreeSet;

pub fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn is_key_line(line: &str, key: &str) -> bool {
    [
        format!("{key}:"),
        format!("\"{key}\":"),
        format!("'{key}':"),
    ]
    .iter()
    .any(|header| line.starts_with(header.as_str()))
}

/// The top-level (column 0) block introduced by `key:`: that line plus every following
/// line that is blank, a comment or indented.
pub fn top_level_block(yaml: &str, key: &str) -> Option<Vec<String>> {
    let lines: Vec<&str> = yaml.lines().collect();
    let start = lines.iter().position(|line| is_key_line(line, key))?;
    let mut block = vec![lines[start].to_owned()];
    for line in &lines[start + 1..] {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || indent_of(line) > 0 {
            block.push((*line).to_owned());
        } else {
            break;
        }
    }
    Some(block)
}

/// Identifier-like words (letters, digits, `_`, `-`) of a block of lines.
pub fn identifiers(lines: &[String]) -> BTreeSet<String> {
    lines
        .iter()
        .flat_map(|line| {
            line.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
                .filter(|word| !word.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Lines with backslash continuations folded into one logical line, comments kept.
pub fn logical_lines(yaml: &str) -> Vec<String> {
    let mut logical = Vec::new();
    let mut pending = String::new();
    for line in yaml.lines() {
        let trimmed = line.trim_end();
        if let Some(without_slash) = trimmed.strip_suffix('\\') {
            pending.push_str(without_slash.trim());
            pending.push(' ');
        } else {
            pending.push_str(trimmed.trim());
            logical.push(std::mem::take(&mut pending));
        }
    }
    if !pending.is_empty() {
        logical.push(pending);
    }
    logical
}

/// Logical lines without blank lines and without comment lines.
pub fn command_lines(yaml: &str) -> Vec<String> {
    logical_lines(yaml)
        .into_iter()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

/// Values of every `key:` line at any depth (also after a `- ` list marker), with
/// trailing comments and quotes removed.
pub fn key_values(yaml: &str, key: &str) -> Vec<String> {
    let header = format!("{key}:");
    yaml.lines()
        .filter_map(|line| {
            let trimmed = line.trim_start();
            let trimmed = trimmed.strip_prefix("- ").unwrap_or(trimmed).trim_start();
            let value = trimmed.strip_prefix(header.as_str())?;
            let value = value.split('#').next().unwrap_or("").trim();
            Some(value.trim_matches(['"', '\'']).to_owned())
        })
        .collect()
}

/// Every block introduced by a `key:` line at any depth: the line itself plus the more
/// deeply indented lines below it, as one lower-case string with squashed whitespace.
pub fn nested_blocks(yaml: &str, key: &str) -> Vec<String> {
    let lines: Vec<&str> = yaml.lines().collect();
    let header = format!("{key}:");
    let mut blocks = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if !line.trim_start().starts_with(header.as_str()) {
            continue;
        }
        let indent = indent_of(line);
        let mut block = vec![line.trim()];
        for next in &lines[index + 1..] {
            let trimmed = next.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if indent_of(next) > indent {
                block.push(trimmed);
            } else {
                break;
            }
        }
        blocks.push(
            block
                .join(" ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase(),
        );
    }
    blocks
}

/// Values of every `uses:` line, with quotes and trailing comments removed.
pub fn uses_references(yaml: &str) -> Vec<String> {
    yaml.lines()
        .filter_map(|line| {
            let trimmed = line.trim_start();
            let trimmed = trimmed.strip_prefix("- ").unwrap_or(trimmed).trim_start();
            let value = trimmed.strip_prefix("uses:")?.trim();
            let value = value
                .split(|c: char| c.is_whitespace() || c == '#')
                .next()
                .unwrap_or("");
            Some(value.trim_matches(['"', '\'']).to_owned())
        })
        .collect()
}

/// A full-length (40 hex digit) commit SHA.
pub fn is_full_sha(reference: &str) -> bool {
    reference.len() == 40 && reference.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Why a `uses:` reference is not pinned to an immutable commit, if it is not.
pub fn unpinned_reason(reference: &str) -> Option<String> {
    if reference.starts_with("./") {
        return None;
    }
    if let Some(image) = reference.strip_prefix("docker://") {
        let digest = image.split_once("@sha256:").map(|(_, d)| d);
        let pinned =
            digest.is_some_and(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()));
        return (!pinned).then(|| "docker image is not pinned to an @sha256 digest".to_owned());
    }
    match reference.split_once('@') {
        None => Some("no @ref at all".to_owned()),
        Some((_, git_ref)) if is_full_sha(git_ref) => None,
        Some((_, git_ref)) => Some(format!(
            "ref `{git_ref}` is not a full 40-hex-digit commit SHA"
        )),
    }
}

/// One `cargo <subcommand> ...` command found in a workflow line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoInvocation {
    pub subcommand: String,
    /// The words between the subcommand and the first standalone `--`: what cargo itself
    /// receives.
    pub cargo_args: Vec<String>,
    /// The words after the first standalone `--`. They go to the compiler, to clippy or
    /// to the test harness, never to cargo.
    pub passthrough: Vec<String>,
}

impl CargoInvocation {
    /// True when cargo itself receives `flag`.
    pub fn passes(&self, flag: &str) -> bool {
        self.cargo_args.iter().any(|arg| arg == flag)
    }
}

/// `# comment` at the end of a line: a `#` that starts the line or follows whitespace.
pub fn strip_shell_comment(line: &str) -> &str {
    let mut after_space = true;
    for (index, c) in line.char_indices() {
        if c == '#' && after_space {
            return &line[..index];
        }
        after_space = c.is_whitespace();
    }
    line
}

/// `key: rest` when the line starts with a YAML mapping key.
fn leading_yaml_key(text: &str) -> Option<(&str, &str)> {
    let (word, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    let key = word.strip_suffix(':')?;
    let is_key = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    is_key.then_some((key, rest.trim_start()))
}

/// The cargo command in one simple shell command, if there is one.
fn cargo_invocation_in(command: &str) -> Option<CargoInvocation> {
    let words: Vec<&str> = command
        .split_whitespace()
        .map(|word| word.trim_matches(['"', '\'']))
        .collect();
    let at = words.iter().position(|word| *word == "cargo")?;
    let mut rest = words[at + 1..]
        .iter()
        .copied()
        .skip_while(|word| word.starts_with('+'));
    let subcommand = rest.next()?.to_owned();
    let mut cargo_args = Vec::new();
    let mut passthrough = Vec::new();
    let mut after_separator = false;
    for word in rest {
        if word == "--" && !after_separator {
            after_separator = true;
        } else if after_separator {
            passthrough.push(word.to_owned());
        } else {
            cargo_args.push(word.to_owned());
        }
    }
    Some(CargoInvocation {
        subcommand,
        cargo_args,
        passthrough,
    })
}

/// The shell text that one workflow line runs, or `None` when the line runs nothing.
///
/// * A trailing `# comment` is ignored.
/// * A line that is a YAML `key: value` pair counts only when the key is `run`: a step
///   whose `name:` says `rustup show` or `cargo fmt` runs neither.
/// * Any other line is taken as a continuation line of a `run: |` block, that is, as a
///   command.
pub fn shell_command_text(line: &str) -> Option<String> {
    let text = strip_shell_comment(line).trim();
    let text = text.strip_prefix("- ").unwrap_or(text).trim_start();
    match leading_yaml_key(text) {
        Some(("run", rest)) => Some(rest.to_owned()),
        Some(_) => None,
        None => Some(text.to_owned()),
    }
}

/// The cargo commands that one workflow line runs.
///
/// * What the line runs is read by `shell_command_text`.
/// * A line that chains commands with `&&`, `||`, `;` or `|` yields one invocation per
///   cargo command, each with its own arguments.
/// * A `+toolchain` word after `cargo` is skipped when looking for the subcommand.
pub fn cargo_invocations(line: &str) -> Vec<CargoInvocation> {
    let Some(command_text) = shell_command_text(line) else {
        return Vec::new();
    };
    command_text
        .split([';', '|', '&'])
        .filter_map(cargo_invocation_in)
        .collect()
}

/// The words of one shell text. Whitespace, quotes, backticks, `$`, brackets, redirections
/// and command separators all end a word, so `cargo`, `"cargo"`, `$(cargo` and a
/// backtick-quoted `cargo` each yield the word `cargo`.
pub fn shell_words(text: &str) -> Vec<String> {
    text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | '`' | '$' | '(' | ')' | '{' | '}' | '<' | '>' | ';' | '|' | '&' | '\\'
            )
    })
    .filter(|word| !word.is_empty())
    .map(str::to_owned)
    .collect()
}

/// True when a workflow line runs `<program> <subcommand>`: the two words next to each
/// other in one simple command (`rustup show`). A program that is named by path counts as
/// the program. A step `name:` that merely says the words runs nothing.
pub fn runs_command(line: &str, program: &str, subcommand: &str) -> bool {
    let Some(text) = shell_command_text(line) else {
        return false;
    };
    text.split([';', '|', '&']).any(|simple_command| {
        shell_words(simple_command)
            .windows(2)
            .any(|pair| pair[0].rsplit('/').next() == Some(program) && pair[1] == subcommand)
    })
}

/// The subcommand of every `cargo` that one workflow line runs, wherever in its shell text
/// the program stands (inside `$( )` or backticks as well). A program called `cargo` by
/// path (`/usr/bin/cargo`) counts. The words between `cargo` and its subcommand that start
/// with `+` (a toolchain) or `-` (a flag) are skipped, so `cargo +nightly --locked
/// publish` yields `publish`. A `cargo` followed by nothing but flags runs no subcommand
/// and yields nothing. A cargo subcommand started as its own program, `cargo-publish`,
/// yields `publish`.
pub fn cargo_subcommands(line: &str) -> Vec<String> {
    let Some(text) = shell_command_text(line) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for simple_command in text.split([';', '|', '&']) {
        let words = shell_words(simple_command);
        for (index, word) in words.iter().enumerate() {
            let program = word.rsplit('/').next().unwrap_or(word);
            if let Some(subcommand) = program.strip_prefix("cargo-") {
                found.push(subcommand.to_owned());
            } else if program == "cargo" {
                let subcommand = words[index + 1..]
                    .iter()
                    .find(|next| !next.starts_with('+') && !next.starts_with('-'));
                if let Some(subcommand) = subcommand {
                    found.push(subcommand.clone());
                }
            }
        }
    }
    found
}

/// Splits `text` at the commas that are not nested inside brackets or braces.
fn split_top_level(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (index, c) in text.char_indices() {
        match c {
            '[' | '{' => depth += 1,
            ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&text[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

/// Whether every `[` and `{` of `text` is closed and nothing is closed that was not opened.
/// A flow collection that is not balanced is cut off, and what remains cannot be trusted.
fn is_balanced(text: &str) -> bool {
    let mut depth = 0usize;
    for c in text.chars() {
        match c {
            '[' | '{' => depth += 1,
            ']' | '}' => match depth.checked_sub(1) {
                Some(outer) => depth = outer,
                None => return false,
            },
            _ => {}
        }
    }
    depth == 0
}

fn unquoted(text: &str) -> String {
    text.trim().trim_matches(['"', '\'']).to_owned()
}

/// What follows the colon on the header line of a block: `permissions: {}` gives `{}`,
/// `on:` gives the empty string. A trailing comment is dropped.
fn inline_value(header: &str) -> &str {
    strip_shell_comment(header)
        .split_once(':')
        .map_or("", |(_, rest)| rest)
        .trim()
}

/// The non-blank, non-comment lines below the header of `block`, as `top_level_block`
/// returns it.
fn child_lines(block: &[String]) -> Vec<&String> {
    block[1..]
        .iter()
        .filter(|line| {
            let trimmed = line.trim();
            !trimmed.is_empty() && !trimmed.starts_with('#')
        })
        .collect()
}

/// The exact set of events that the top-level `on:` key lists. The key may be written as
/// a block mapping (`push:` and `pull_request:` on their own lines), as a block sequence
/// (`- push`), as a flow sequence (`[push, pull_request]`), as a flow mapping or as one
/// event name (`on: push`). A form that cannot be read is an error, not an empty set: a
/// reader that shrugged it off would let every allow-list pass for the wrong reason.
pub fn workflow_events(yaml: &str) -> Result<BTreeSet<String>, String> {
    let block =
        top_level_block(yaml, "on").ok_or_else(|| "there is no top-level `on:` key".to_owned())?;
    let inline = inline_value(&block[0]);
    let mut events = BTreeSet::new();
    if inline.is_empty() {
        let children = child_lines(&block);
        let base = children
            .iter()
            .map(|line| indent_of(line))
            .min()
            .ok_or_else(|| "`on:` has no events below it".to_owned())?;
        for line in children.iter().filter(|line| indent_of(line) == base) {
            let text = strip_shell_comment(line).trim();
            let text = text.strip_prefix("- ").unwrap_or(text);
            events.insert(unquoted(text.split(':').next().unwrap_or(text)));
        }
    } else if let Some(inner) = inline.strip_prefix('[') {
        let inner = inner
            .strip_suffix(']')
            .filter(|_| is_balanced(inline))
            .ok_or_else(|| format!("the flow sequence `{inline}` does not end on its line"))?;
        events.extend(split_top_level(inner).into_iter().map(unquoted));
    } else if let Some(inner) = inline.strip_prefix('{') {
        let inner = inner
            .strip_suffix('}')
            .filter(|_| is_balanced(inline))
            .ok_or_else(|| format!("the flow mapping `{inline}` does not end on its line"))?;
        events.extend(
            split_top_level(inner)
                .into_iter()
                .map(|part| unquoted(part.split(':').next().unwrap_or(part))),
        );
    } else {
        events.insert(unquoted(inline));
    }
    events.remove("");
    if events.is_empty() {
        return Err("`on:` lists no event".to_owned());
    }
    Ok(events)
}

/// One `key: value` pair of a flat mapping, both sides unquoted.
fn flat_entry(text: &str) -> Result<(String, String), String> {
    let (key, value) = text
        .split_once(':')
        .ok_or_else(|| format!("`{}` is not a `key: value` entry", text.trim()))?;
    Ok((unquoted(key), unquoted(value)))
}

/// The entries of the top-level (column 0) `permissions:` block, in file order, as
/// `(scope, access)` pairs. The block may be a block mapping or an inline flow mapping.
/// The shorthands `read-all` and `write-all`, and anything nested, are errors: they cannot
/// be compared with a list of scopes.
pub fn top_level_permissions(yaml: &str) -> Result<Vec<(String, String)>, String> {
    let block = top_level_block(yaml, "permissions")
        .ok_or_else(|| "there is no top-level `permissions:` key".to_owned())?;
    let inline = inline_value(&block[0]);
    if !inline.is_empty() {
        let inner = inline
            .strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
            .filter(|_| is_balanced(inline))
            .ok_or_else(|| {
                format!(
                    "`permissions:` must be a mapping of scopes, found the shorthand `{inline}`"
                )
            })?;
        return split_top_level(inner)
            .into_iter()
            .filter(|part| !part.trim().is_empty())
            .map(flat_entry)
            .collect();
    }
    let children = child_lines(&block);
    let base = children
        .iter()
        .map(|line| indent_of(line))
        .min()
        .unwrap_or(0);
    let mut entries = Vec::new();
    for line in children {
        if indent_of(line) != base {
            return Err(format!(
                "`{}` is nested below a scope; the block must be a flat mapping",
                line.trim()
            ));
        }
        entries.push(flat_entry(strip_shell_comment(line))?);
    }
    Ok(entries)
}
