//! Fault-tolerant tokenizer and parser for FastFinder query strings.

use crate::ast::{Clause, OrGroup, Query, SizeFilter, Term, TimeFilter};
use ff_core::FileCategory;

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Or,
    Word(String),
}

/// Parses a live user query string into a `Query` AST without ever panicking.
pub fn parse_query(input: &str) -> Query {
    let tokens = tokenize(input);
    let mut clauses: Vec<OrGroup> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    let mut current_group: OrGroup = Vec::new();
    let mut expect_or_rhs = false;

    for token in tokens {
        match token {
            Token::Or => {
                if !current_group.is_empty() {
                    expect_or_rhs = true;
                }
            }
            Token::Word(raw) => {
                if let Some(clause) = parse_clause(&raw, &mut warnings) {
                    if expect_or_rhs {
                        current_group.push(clause);
                        expect_or_rhs = false;
                    } else {
                        if !current_group.is_empty() {
                            clauses.push(std::mem::take(&mut current_group));
                        }
                        current_group.push(clause);
                    }
                } else {
                    expect_or_rhs = false;
                }
            }
        }
    }

    if !current_group.is_empty() {
        clauses.push(current_group);
    }

    Query { clauses, warnings }
}

fn tokenize(input: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut buf = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                if !in_quotes && !buf.is_empty() {
                    tokens.push(Token::Word(std::mem::take(&mut buf)));
                }
            }
            '|' if !in_quotes => {
                if !buf.is_empty() {
                    tokens.push(Token::Word(std::mem::take(&mut buf)));
                }
                tokens.push(Token::Or);
            }
            c if c.is_whitespace() && !in_quotes => {
                if !buf.is_empty() {
                    tokens.push(Token::Word(std::mem::take(&mut buf)));
                }
            }
            '\\' if in_quotes => {
                if let Some(&next) = chars.peek() {
                    if next == '"' || next == '\\' {
                        buf.push(next);
                        chars.next();
                    } else {
                        buf.push(ch);
                    }
                } else {
                    buf.push(ch);
                }
            }
            _ => buf.push(ch),
        }
    }

    if !buf.is_empty() {
        tokens.push(Token::Word(buf));
    }

    tokens
}

fn parse_clause(raw: &str, warnings: &mut Vec<String>) -> Option<Clause> {
    let (negated, body) = if let Some(rest) = raw.strip_prefix('!') {
        (true, rest)
    } else {
        (false, raw)
    };

    if body.is_empty() {
        return None;
    }

    let term = if let Some(fuzzy) = body.strip_prefix('~') {
        if fuzzy.is_empty() {
            return None;
        }
        Term::Fuzzy(fuzzy.to_string())
    } else if let Some(ext_glob) = body.strip_prefix("*.") {
        if ext_glob.is_empty() {
            Term::NameSubstring(body.to_string())
        } else {
            let exts = split_exts(ext_glob);
            if exts.is_empty() {
                return None;
            }
            Term::Ext(exts)
        }
    } else if let Some((key, val)) = body.split_once(':') {
        parse_key_value(key, val, warnings)?
    } else {
        Term::NameSubstring(body.to_string())
    };

    Some(Clause { negated, term })
}

fn parse_key_value(key: &str, val: &str, warnings: &mut Vec<String>) -> Option<Term> {
    let key_lower = key.to_ascii_lowercase();
    match key_lower.as_str() {
        "ext" => {
            let exts = split_exts(val);
            if exts.is_empty() {
                warnings.push(format!("empty ext filter in '{key}:{val}'"));
                None
            } else {
                Some(Term::Ext(exts))
            }
        }
        "size" => match parse_size_filter(val) {
            Some(sf) => Some(Term::Size(sf)),
            None => {
                warnings.push(format!("invalid size filter '{val}'"));
                None
            }
        },
        "dm" | "modified" => match parse_time_filter(val) {
            Some(tf) => Some(Term::Modified(tf)),
            None => {
                warnings.push(format!("invalid date filter '{val}'"));
                None
            }
        },
        "type" | "tipo" => match FileCategory::from_str_alias(val) {
            Some(FileCategory::Folder) => Some(Term::OnlyFolders),
            Some(cat) => Some(Term::Category(cat)),
            None => {
                warnings.push(format!("unknown category '{val}'"));
                None
            }
        },
        "folder" | "dir" | "carpeta" => {
            if val.is_empty() {
                Some(Term::OnlyFolders)
            } else {
                // `folder:projects` matches folder names containing `projects`?
                // Wait: treat `folder:` alone as OnlyFolders; if a value is attached,
                // keep NameSubstring if user typed e.g. `folder:foo`? Better: warn if non-empty
                // or match path/name cleanly. Let's match PathContains(val) when non-empty!
                Some(Term::PathContains(val.to_string()))
            }
        }
        "file" | "archivo" => {
            if val.is_empty() {
                Some(Term::OnlyFiles)
            } else {
                Some(Term::NameSubstring(val.to_string()))
            }
        }
        "path" | "ruta" | "in" => {
            if val.is_empty() {
                None
            } else {
                Some(Term::PathContains(val.to_string()))
            }
        }
        "content" | "contenido" => {
            if val.is_empty() {
                warnings.push("empty content filter".to_string());
                None
            } else {
                Some(Term::Content(val.to_string()))
            }
        }
        _ => {
            // Preserve unknown `foo:bar` (e.g., Windows drive `C:\foo` or literal text)
            Some(Term::NameSubstring(format!("{key}:{val}")))
        }
    }
}

fn split_exts(val: &str) -> Vec<String> {
    val.split([';', ','])
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_size_filter(val: &str) -> Option<SizeFilter> {
    let s = val.trim();
    if s.is_empty() {
        return None;
    }
    if let Some((a, b)) = s.split_once("..") {
        let lo = parse_byte_size(a)?;
        let hi = parse_byte_size(b)?;
        let (min_v, max_v) = if lo <= hi { (lo, hi) } else { (hi, lo) };
        return Some(SizeFilter::Range(min_v, max_v));
    }
    if let Some(rest) = s.strip_prefix(">=") {
        return parse_byte_size(rest).map(SizeFilter::Gte);
    }
    if let Some(rest) = s.strip_prefix("<=") {
        return parse_byte_size(rest).map(SizeFilter::Lte);
    }
    if let Some(rest) = s.strip_prefix('>') {
        return parse_byte_size(rest).map(SizeFilter::Gt);
    }
    if let Some(rest) = s.strip_prefix('<') {
        return parse_byte_size(rest).map(SizeFilter::Lt);
    }
    parse_byte_size(s).map(SizeFilter::Eq)
}

fn parse_byte_size(raw: &str) -> Option<u64> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    let split_idx = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(s.len());
    let (num_part, unit_part) = s.split_at(split_idx);
    if num_part.is_empty() {
        return None;
    }
    let num: f64 = num_part.parse().ok()?;
    if !num.is_finite() || num < 0.0 {
        return None;
    }
    let mult: f64 = match unit_part.trim() {
        "" | "b" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        "m" | "mb" | "mib" => 1024.0 * 1024.0,
        "g" | "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" | "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((num * mult) as u64)
}

fn parse_time_filter(raw: &str) -> Option<TimeFilter> {
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "today" | "hoy" => Some(TimeFilter::Today),
        "yesterday" | "ayer" => Some(TimeFilter::Yesterday),
        _ if s.starts_with("last") && s.ends_with('d') => {
            let num_str = s.strip_prefix("last")?.strip_suffix('d')?;
            let days: u32 = num_str.parse().ok()?;
            Some(TimeFilter::LastDays(days))
        }
        _ if s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()) => {
            let year: i32 = s.parse().ok()?;
            Some(TimeFilter::Year(year))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_complex_everything_and_modern_dsl() {
        let q = parse_query(r#"ext:rs;toml size:>10kb !target "fast finder" | cargo dm:last7d"#);
        assert!(q.warnings.is_empty());
        assert_eq!(q.clauses.len(), 5);

        assert_eq!(
            q.clauses[0],
            vec![Clause {
                negated: false,
                term: Term::Ext(vec!["rs".into(), "toml".into()]),
            }]
        );
        assert_eq!(
            q.clauses[1],
            vec![Clause {
                negated: false,
                term: Term::Size(SizeFilter::Gt(10 * 1024)),
            }]
        );
        assert_eq!(
            q.clauses[2],
            vec![Clause {
                negated: true,
                term: Term::NameSubstring("target".into()),
            }]
        );
        assert_eq!(
            q.clauses[3],
            vec![
                Clause {
                    negated: false,
                    term: Term::NameSubstring("fast finder".into()),
                },
                Clause {
                    negated: false,
                    term: Term::NameSubstring("cargo".into()),
                },
            ]
        );
        assert_eq!(
            q.clauses[4],
            vec![Clause {
                negated: false,
                term: Term::Modified(TimeFilter::LastDays(7)),
            }]
        );
    }

    #[test]
    fn parses_size_ranges_globs_fuzzy_and_degrades_gracefully() {
        let q = parse_query("*.pdf size:1mb..50mb ~fnd folder: type:imagenes size:xyz");
        assert_eq!(q.warnings.len(), 1);
        assert_eq!(q.clauses.len(), 5);
        assert_eq!(q.clauses[0][0].term, Term::Ext(vec!["pdf".into()]));
        assert_eq!(
            q.clauses[1][0].term,
            Term::Size(SizeFilter::Range(1024 * 1024, 50 * 1024 * 1024))
        );
        assert_eq!(q.clauses[2][0].term, Term::Fuzzy("fnd".into()));
        assert_eq!(q.clauses[3][0].term, Term::OnlyFolders);
        assert_eq!(q.clauses[4][0].term, Term::Category(FileCategory::Image));
    }

    #[test]
    fn keeps_windows_drive_colon_as_substring() {
        let q = parse_query("C:\\Windows");
        assert!(q.warnings.is_empty());
        assert_eq!(
            q.clauses[0][0].term,
            Term::NameSubstring("C:\\Windows".into())
        );
    }

    #[test]
    fn parses_quoted_content_filter() {
        let q = parse_query(r#"ext:rs content:"fn main" !target"#);
        assert!(q.warnings.is_empty());
        assert_eq!(q.clauses.len(), 3);
        assert_eq!(q.clauses[1][0].term, Term::Content("fn main".into()));
    }
}
