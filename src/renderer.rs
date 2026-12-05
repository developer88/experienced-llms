use regex::Regex;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use crate::config;
use crate::db;
use crate::models::{FactCategory, MemoryFact};

fn re_comment() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)<!--.*?-->").expect("valid comment regex"))
}

fn re_timestamps() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?im)^\s*(?:last consolidated|generated at|timestamp)(?:\s*[:=]|\s+\d).*$\n?")
            .expect("valid timestamp regex")
    })
}

fn re_newlines() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\n{3,}").expect("valid newlines regex"))
}

/// Strips HTML comments and generation timestamps to enforce zero token waste.
pub fn clean_markdown_experience(raw_md: &str) -> String {
    let cleaned = re_comment().replace_all(raw_md, "");
    let cleaned = re_timestamps().replace_all(&cleaned, "");
    let cleaned = re_newlines().replace_all(&cleaned, "\n\n");

    format!("{}\n", cleaned.trim())
}

/// Renders clean, authoritative EXPERIENCE.md directly from active SQLite facts without calling LLM.
pub fn render_active_experience_markdown(facts: &[MemoryFact], max_words: Option<usize>) -> String {
    let sections: [(&[FactCategory], &str); 4] = [
        (
            &[FactCategory::UserPreference],
            "## 1. User Directives & Preferences",
        ),
        (
            &[
                FactCategory::DefensiveHeuristic,
                FactCategory::TechnicalDecision,
            ],
            "## 2. Defensive Safeguards & Heuristics",
        ),
        (
            &[FactCategory::ProjectGotcha],
            "## 3. Anti-Patterns & Critical Gotchas",
        ),
        (
            &[FactCategory::MistakeCorrection],
            "## 4. Mistake Corrections & Fixes",
        ),
    ];

    let mut lines = vec!["# Master AI Experience".to_string(), "".to_string()];

    let mut seen_statements = HashSet::new();
    for (cat_enums, header) in sections {
        let matching: Vec<&MemoryFact> = facts
            .iter()
            .filter(|f| cat_enums.contains(&f.category))
            .collect();
        lines.push(header.to_string());
        let mut has_items = false;

        for f in matching {
            let statement = f.rule_statement.trim();
            let key = statement.to_lowercase();
            if !seen_statements.contains(&key) {
                seen_statements.insert(key);
                has_items = true;
                let scope_prefix = if !f.scope.is_empty() && f.scope != "global" {
                    format!("({}): ", f.scope)
                } else {
                    "".to_string()
                };
                let reason_suffix = match &f.context_reason {
                    Some(r) if !r.trim().is_empty() => format!(" *(Reason: {})*", r.trim()),
                    _ => "".to_string(),
                };
                lines.push(format!("- {}{}{}", scope_prefix, statement, reason_suffix));
            }
        }

        if !has_items {
            lines.push("- *(None recorded yet)*".to_string());
        }
        lines.push("".to_string());
    }

    let mut rendered = format!("{}\n", lines.join("\n").trim());

    if let Some(limit) = max_words {
        let words: Vec<&str> = rendered.split_whitespace().collect();
        if words.len() > limit {
            rendered = format!("{}\n", words[..limit].join(" ").trim());
        }
    }

    clean_markdown_experience(&rendered)
}

/// Query active facts from SQLite and rebuild the master EXPERIENCE.md file.
pub fn rebuild_master_experience(
    db_path: Option<&Path>,
    max_words: Option<usize>,
) -> Result<(usize, String), rusqlite::Error> {
    config::ensure_directories().map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })?;

    let conn = db::get_connection(db_path)?;
    let active_facts = db::get_active_facts(&conn, None)?;
    let rendered_md = render_active_experience_markdown(&active_facts, max_words);

    let master_file = config::get_master_experience_file();
    fs::write(master_file, &rendered_md).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })?;

    Ok((active_facts.len(), rendered_md))
}
