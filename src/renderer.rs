use regex::Regex;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use crate::config;
use crate::db;
use crate::models::{FactCategory, FactStatus, MemoryFact};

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

fn re_reason_suffix() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s*\*\(Reason:[^)]*\)\*").expect("valid reason suffix regex"))
}

fn count_words(s: &str) -> usize {
    s.split_whitespace().count()
}

/// Truncates arbitrary Markdown to fit within `max_words` while preserving headings and complete bullets.
pub fn truncate_markdown_preserving_structure(md: &str, max_words: usize) -> String {
    let cleaned = clean_markdown_experience(md);
    if count_words(&cleaned) <= max_words {
        return cleaned;
    }

    if max_words == 0 {
        return String::new();
    }

    // First pass: strip `*(Reason: ...)*` suffixes to retain as many rules as possible.
    let without_reasons = re_reason_suffix().replace_all(&cleaned, "").to_string();
    let without_reasons = clean_markdown_experience(&without_reasons);
    if count_words(&without_reasons) <= max_words {
        return without_reasons;
    }

    // Second pass: line/bullet-level budget truncation preserving section structure.
    let mut title_line: Option<String> = None;
    let mut sections: Vec<(Option<String>, Vec<String>)> = Vec::new();
    let mut current_header: Option<String> = None;
    let mut current_items: Vec<String> = Vec::new();

    for raw_line in without_reasons.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if title_line.is_none() && trimmed.starts_with("# ") {
            title_line = Some(trimmed.to_string());
            continue;
        }
        if trimmed.starts_with("## ") || trimmed.starts_with("### ") {
            if current_header.is_some() || !current_items.is_empty() {
                sections.push((current_header.take(), std::mem::take(&mut current_items)));
            }
            current_header = Some(trimmed.to_string());
            continue;
        }
        if trimmed == "- *(None recorded yet)*" {
            continue;
        }
        current_items.push(raw_line.trim_end().to_string());
    }
    if current_header.is_some() || !current_items.is_empty() {
        sections.push((current_header, current_items));
    }

    let mut out_lines: Vec<String> = Vec::new();
    let mut used_words: usize = 0;

    if let Some(ref title) = title_line {
        let title_words = count_words(title);
        if title_words <= max_words {
            out_lines.push(title.clone());
            used_words += title_words;
        } else {
            let words: Vec<&str> = title.split_whitespace().take(max_words).collect();
            return format!("{}\n", words.join(" "));
        }
    }

    for (header_opt, items) in sections {
        let header_words = header_opt.as_ref().map(|h| count_words(h)).unwrap_or(0);
        let mut kept_items: Vec<String> = Vec::new();
        let mut section_words = header_words;

        for item in items {
            let w = count_words(&item);
            if used_words + section_words + w <= max_words {
                kept_items.push(item);
                section_words += w;
            }
        }

        // Only emit sections that have at least one kept item (or no header)
        if !kept_items.is_empty() {
            if !out_lines.is_empty() {
                out_lines.push(String::new());
            }
            if let Some(h) = header_opt {
                out_lines.push(h);
            }
            out_lines.extend(kept_items);
            used_words += section_words;
        }
    }

    if out_lines.is_empty() {
        let words: Vec<&str> = without_reasons.split_whitespace().take(max_words).collect();
        return format!("{}\n", words.join(" "));
    }

    clean_markdown_experience(&out_lines.join("\n"))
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

    let rendered = format!("{}\n", lines.join("\n").trim());

    if let Some(limit) = max_words {
        if count_words(&rendered) > limit {
            return render_prioritized_experience_markdown(facts, limit);
        }
    }

    clean_markdown_experience(&rendered)
}

fn render_prioritized_experience_markdown(facts: &[MemoryFact], limit: usize) -> String {
    if limit == 0 {
        return String::new();
    }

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

    // Deduplicate facts and map each to its canonical section index (0..4).
    let mut seen_statements = HashSet::new();
    struct Candidate<'a> {
        section_idx: usize,
        orig_idx: usize,
        fact: &'a MemoryFact,
        bullet_no_reason: String,
    }
    let mut candidates: Vec<Candidate<'_>> = Vec::new();

    for (orig_idx, f) in facts.iter().enumerate() {
        let statement = f.rule_statement.trim();
        let key = statement.to_lowercase();
        if key.is_empty() || !seen_statements.insert(key) {
            continue;
        }
        let section_idx = sections
            .iter()
            .position(|(cats, _)| cats.contains(&f.category))
            .unwrap_or(1);
        let scope_prefix = if !f.scope.is_empty() && f.scope != "global" {
            format!("({}): ", f.scope)
        } else {
            String::new()
        };
        let bullet_no_reason = format!("- {}{}", scope_prefix, statement);
        candidates.push(Candidate {
            section_idx,
            orig_idx,
            fact: f,
            bullet_no_reason,
        });
    }

    // First try rendering without `*(Reason: ...)*` if it fits.
    let mut no_reason_buckets: [Vec<String>; 4] = Default::default();
    for c in &candidates {
        no_reason_buckets[c.section_idx].push(c.bullet_no_reason.clone());
    }
    let mut full_no_reason = vec!["# Master AI Experience".to_string(), String::new()];
    for (idx, (_, header)) in sections.iter().enumerate() {
        if !no_reason_buckets[idx].is_empty() {
            full_no_reason.push((*header).to_string());
            full_no_reason.extend(no_reason_buckets[idx].iter().cloned());
            full_no_reason.push(String::new());
        }
    }
    let no_reason_md = clean_markdown_experience(&full_no_reason.join("\n"));
    if count_words(&no_reason_md) <= limit {
        return no_reason_md;
    }

    // Priority sort: user_verified > higher confidence > newer id/updated_at > original order.
    candidates.sort_by(|a, b| {
        let a_ver = a.fact.status == FactStatus::UserVerified;
        let b_ver = b.fact.status == FactStatus::UserVerified;
        b_ver
            .cmp(&a_ver)
            .then_with(|| {
                b.fact
                    .confidence
                    .partial_cmp(&a.fact.confidence)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| b.fact.id.unwrap_or(0).cmp(&a.fact.id.unwrap_or(0)))
            .then_with(|| a.orig_idx.cmp(&b.orig_idx))
    });

    let title = "# Master AI Experience";
    let title_words = count_words(title);
    if title_words > limit {
        let words: Vec<&str> = title.split_whitespace().take(limit).collect();
        return format!("{}\n", words.join(" "));
    }

    let mut used_words = title_words;
    let mut section_included = [false; 4];
    let mut selected_buckets: [Vec<(usize, String)>; 4] = Default::default();

    for c in candidates {
        let header_cost = if section_included[c.section_idx] {
            0
        } else {
            count_words(sections[c.section_idx].1)
        };
        let bullet_cost = count_words(&c.bullet_no_reason);
        if used_words + header_cost + bullet_cost <= limit {
            section_included[c.section_idx] = true;
            used_words += header_cost + bullet_cost;
            selected_buckets[c.section_idx].push((c.orig_idx, c.bullet_no_reason));
        }
    }

    let mut out = vec![title.to_string(), String::new()];
    for (idx, (_, header)) in sections.iter().enumerate() {
        if !selected_buckets[idx].is_empty() {
            selected_buckets[idx].sort_by_key(|(orig, _)| *orig);
            out.push((*header).to_string());
            for (_, b) in &selected_buckets[idx] {
                out.push(b.clone());
            }
            out.push(String::new());
        }
    }

    clean_markdown_experience(&out.join("\n"))
}

/// Render active facts filtered to `scope` (plus `global` facts) without modifying EXPERIENCE.md.
pub fn render_scoped_experience(
    db_path: Option<&Path>,
    scope: &str,
    max_words: Option<usize>,
) -> Result<(usize, String), rusqlite::Error> {
    let conn = db::get_connection(db_path)?;
    let scoped_facts = db::get_active_facts(&conn, Some(scope))?;
    let rendered_md = render_active_experience_markdown(&scoped_facts, max_words);
    Ok((scoped_facts.len(), rendered_md))
}

/// Query active facts from SQLite and rebuild `EXPERIENCE.md` inside `home_dir`.
pub fn rebuild_master_experience_in(
    home_dir: &Path,
    db_path: Option<&Path>,
    max_words: Option<usize>,
) -> Result<(usize, String), rusqlite::Error> {
    config::ensure_directories_in(home_dir).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })?;

    let conn = db::get_connection(db_path)?;
    let active_facts = db::get_active_facts(&conn, None)?;
    let rendered_md = render_active_experience_markdown(&active_facts, max_words);

    let master_file = home_dir.join("EXPERIENCE.md");
    let tmp_name = format!(".EXPERIENCE.md.tmp.{}", std::process::id());
    let tmp_path = home_dir.join(tmp_name);
    if let Err(e) = fs::write(&tmp_path, &rendered_md) {
        let _ = fs::remove_file(&tmp_path);
        return Err(rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(e),
        ));
    }
    if let Err(e) = fs::rename(&tmp_path, &master_file) {
        let _ = fs::remove_file(&tmp_path);
        return Err(rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(e),
        ));
    }

    Ok((active_facts.len(), rendered_md))
}

/// Query active facts from SQLite and rebuild the master EXPERIENCE.md file.
pub fn rebuild_master_experience(
    db_path: Option<&Path>,
    max_words: Option<usize>,
) -> Result<(usize, String), rusqlite::Error> {
    let home = config::get_experienced_home();
    rebuild_master_experience_in(&home, db_path, max_words)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::FactCategory;

    #[test]
    fn test_rebuild_master_experience_in_respects_home_dir_and_is_atomic() {
        let dir = std::env::temp_dir().join(format!("exp_renderer_unit_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("memory.db");
        let conn = db::init_db(Some(&db_path)).unwrap();
        let fact = MemoryFact::new(FactCategory::UserPreference, "Run npm in WSL");
        db::insert_fact(&conn, &fact).unwrap();
        drop(conn);

        let (count, md) = rebuild_master_experience_in(&dir, Some(&db_path), Some(200)).unwrap();
        assert_eq!(count, 1);
        assert!(md.contains("Run npm in WSL"));
        assert!(dir.join("EXPERIENCE.md").exists());
        let leftover_tmp = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().contains(".tmp."));
        assert!(!leftover_tmp, "temp file must be renamed away");
        let _ = fs::remove_dir_all(&dir);
    }
}
