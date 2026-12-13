//! A deliberately small TOML reader: tables, array-of-tables headers, `key = value`
//! lines, comments, quoted strings and multi-line arrays. Values stay as raw text; the
//! helpers below interpret the few shapes the manifests use.

#[derive(Debug, Clone, Default)]
pub struct Table {
    pub name: String,
    pub entries: Vec<(String, String)>,
}

impl Table {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Toml {
    /// The first table is the root table (name `""`), followed by every `[header]` and
    /// `[[header]]` in file order. A repeated `[[header]]` yields one table per item.
    pub tables: Vec<Table>,
}

/// Tracks whether a character sits inside a basic or literal string.
#[derive(Default)]
struct Quotes {
    basic: bool,
    literal: bool,
    escaped: bool,
}

impl Quotes {
    /// Feeds one character; returns true when it is structural (outside every string
    /// and not itself a quote character).
    fn structural(&mut self, c: char) -> bool {
        if self.basic {
            if self.escaped {
                self.escaped = false;
            } else if c == '\\' {
                self.escaped = true;
            } else if c == '"' {
                self.basic = false;
            }
            false
        } else if self.literal {
            if c == '\'' {
                self.literal = false;
            }
            false
        } else if c == '"' {
            self.basic = true;
            false
        } else if c == '\'' {
            self.literal = true;
            false
        } else {
            true
        }
    }
}

fn strip_comment(line: &str) -> &str {
    let mut quotes = Quotes::default();
    for (index, c) in line.char_indices() {
        if quotes.structural(c) && c == '#' {
            return &line[..index];
        }
    }
    line
}

fn bracket_delta(text: &str) -> i32 {
    let mut quotes = Quotes::default();
    let mut delta = 0;
    for c in text.chars() {
        if quotes.structural(c) {
            match c {
                '[' | '{' => delta += 1,
                ']' | '}' => delta -= 1,
                _ => {}
            }
        }
    }
    delta
}

fn find_assignment(line: &str) -> Option<usize> {
    let mut quotes = Quotes::default();
    for (index, c) in line.char_indices() {
        if quotes.structural(c) && c == '=' {
            return Some(index);
        }
    }
    None
}

impl Toml {
    pub fn parse(text: &str) -> Toml {
        let mut toml = Toml {
            tables: vec![Table::default()],
        };
        let mut lines = text.lines();
        while let Some(raw_line) = lines.next() {
            let line = strip_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            if let Some(inner) = line.strip_prefix("[[").and_then(|l| l.strip_suffix("]]")) {
                toml.tables.push(Table {
                    name: inner.trim().to_owned(),
                    entries: Vec::new(),
                });
            } else if let Some(inner) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                toml.tables.push(Table {
                    name: inner.trim().to_owned(),
                    entries: Vec::new(),
                });
            } else if let Some(eq) = find_assignment(line) {
                let key = line[..eq].trim().trim_matches(['"', '\'']).to_owned();
                let mut value = line[eq + 1..].trim().to_owned();
                let mut depth = bracket_delta(&value);
                while depth > 0 {
                    let Some(next) = lines.next() else { break };
                    let next = strip_comment(next).trim();
                    value.push(' ');
                    value.push_str(next);
                    depth += bracket_delta(next);
                }
                if let Some(table) = toml.tables.last_mut() {
                    table.entries.push((key, value));
                }
            }
        }
        toml
    }

    /// The first table with this exact header name.
    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|table| table.name == name)
    }

    /// Every table with this exact header name (use for `[[array]]` items).
    pub fn tables_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Table> {
        self.tables.iter().filter(move |table| table.name == name)
    }

    pub fn has_table(&self, name: &str) -> bool {
        self.table(name).is_some()
    }

    /// Raw value of `key` in the first table named `table`.
    pub fn raw(&self, table: &str, key: &str) -> Option<&str> {
        self.table(table)?.get(key)
    }
}

/// `"text"` or `'text'` as the string it denotes; anything else is `None`.
pub fn unquote(raw: &str) -> Option<String> {
    let raw = raw.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = raw
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return Some(inner.to_owned());
        }
    }
    None
}

/// `["a", "b",]` as `["a", "b"]`; `None` when it is not an array of plain strings.
pub fn parse_string_array(raw: &str) -> Option<Vec<String>> {
    let inner = raw.trim().strip_prefix('[')?.strip_suffix(']')?;
    let mut items = Vec::new();
    let mut current = String::new();
    let mut quotes = Quotes::default();
    for c in inner.chars() {
        if quotes.structural(c) && c == ',' {
            items.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    items.push(current);
    items
        .into_iter()
        .map(|item| item.trim().to_owned())
        .filter(|item| !item.is_empty())
        .map(|item| unquote(&item))
        .collect()
}

/// A manifest value after following workspace inheritance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Str(String),
    Bool(bool),
    /// Anything else (arrays, inline tables), as raw text.
    Raw(String),
    Absent,
}

fn value_of(raw: &str) -> Value {
    let raw = raw.trim();
    if let Some(text) = unquote(raw) {
        Value::Str(text)
    } else if raw == "true" {
        Value::Bool(true)
    } else if raw == "false" {
        Value::Bool(false)
    } else {
        Value::Raw(raw.to_owned())
    }
}

fn is_inline_workspace_inheritance(raw: &str) -> bool {
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    compact.starts_with('{') && compact.contains("workspace=true")
}

/// The effective value of `[package] <key>` of `manifest`, following
/// `key.workspace = true` and `key = { workspace = true }` into the
/// `[workspace.package]` table of `workspace_root`.
pub fn package_value(manifest: &Toml, workspace_root: &Toml, key: &str) -> Value {
    let package = manifest.table("package");
    let direct = package.and_then(|table| table.get(key));
    let dotted_inheritance = package
        .and_then(|table| table.get(&format!("{key}.workspace")))
        .is_some_and(|raw| raw.trim() == "true");
    let inherits = dotted_inheritance || direct.is_some_and(is_inline_workspace_inheritance);
    let raw = if inherits {
        workspace_root.raw("workspace.package", key)
    } else {
        direct
    };
    raw.map_or(Value::Absent, value_of)
}

/// True when the key is present in `[package]` or `[workspace.package]`, in any form.
pub fn declares_package_key(manifest: &Toml, workspace_root: &Toml, key: &str) -> bool {
    let dotted = format!("{key}.workspace");
    [
        manifest.table("package"),
        workspace_root.table("workspace.package"),
    ]
    .into_iter()
    .flatten()
    .any(|table| table.get(key).is_some() || table.get(&dotted).is_some())
}
