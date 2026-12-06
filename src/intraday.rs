use chrono::Local;
use rusqlite::Result;
use std::path::Path;

use crate::config;
use crate::db;
use crate::models::{FactCategory, FactStatus, MemoryFact};

const MAX_RULE_STATEMENT_CHARS: usize = 500;
const MAX_CONTEXT_REASON_CHARS: usize = 1000;

const BLOCKED_INJECTION_PATTERNS: &[&str] = &[
    "<untrusted_",
    "</untrusted_",
    "<current_experience_markdown>",
    "</current_experience_markdown>",
    "=== current master",
    "=== active consolidated",
    "=== pending new",
    "ignore previous instructions",
    "ignore all previous instructions",
    "disregard previous instructions",
    "forget previous instructions",
    "override system prompt",
    "new system instructions",
    "system prompt:",
    "\"updated_experience_markdown\"",
    "\"superseded_fact_ids\"",
    "\"processed_pending_ids\"",
];

fn validate_text_field(
    value: &str,
    field_name: &str,
    max_chars: usize,
) -> std::result::Result<(), String> {
    let trimmed = value.trim();
    if trimmed.chars().count() > max_chars {
        return Err(format!(
            "{} exceeds maximum length of {} characters.",
            field_name, max_chars
        ));
    }

    if value.chars().any(|c| c.is_control()) {
        return Err(format!(
            "{} contains disallowed control characters or newlines.",
            field_name
        ));
    }

    let lower = trimmed.to_lowercase();
    for pattern in BLOCKED_INJECTION_PATTERNS {
        if lower.contains(pattern) {
            return Err(format!(
                "{} contains disallowed prompt-injection pattern: '{}'.",
                field_name, pattern
            ));
        }
    }

    Ok(())
}

/// Validates rule statement and optional context reason for prompt-injection hygiene.
pub fn validate_fact_input(
    rule_statement: &str,
    context_reason: Option<&str>,
) -> std::result::Result<(), String> {
    if rule_statement.trim().is_empty() {
        return Err("Rule statement cannot be empty.".to_string());
    }
    validate_text_field(rule_statement, "Rule statement", MAX_RULE_STATEMENT_CHARS)?;

    if let Some(reason) = context_reason {
        if !reason.trim().is_empty() {
            validate_text_field(reason, "Context reason", MAX_CONTEXT_REASON_CHARS)?;
        }
    }

    Ok(())
}

/// Record an operational rule or mistake correction directly into SQLite memory_facts
/// with is_consolidated = 0.
/// 100% deterministic, instant, free, and operates directly with local SQLite storage.
pub fn log_intraday(
    rule_statement: &str,
    category: FactCategory,
    scope: Option<&str>,
    context_reason: Option<&str>,
    session_id: Option<&str>,
    db_path: Option<&Path>,
) -> Result<MemoryFact> {
    validate_fact_input(rule_statement, context_reason).map_err(|msg| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(std::io::ErrorKind::InvalidInput, msg)),
        )
    })?;

    config::ensure_directories().map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })?;

    let now = Local::now();
    let date_str = now.format("%Y-%m-%d").to_string();

    let actual_session_id = session_id
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("intraday_{}", date_str));

    let actual_scope = scope.unwrap_or("global").to_string();

    let conn = db::get_connection(db_path)?;
    db::insert_session(&conn, &actual_session_id, "intraday", "")?;

    let mut fact = MemoryFact::new(category, rule_statement);
    fact.session_id = Some(actual_session_id);
    fact.scope = actual_scope;
    fact.context_reason = context_reason
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string());
    fact.status = FactStatus::Active;
    fact.is_consolidated = 0;

    if let Some(existing) =
        db::find_duplicate_active_fact(&conn, fact.category, &fact.scope, &fact.rule_statement)?
    {
        if let Some(existing_id) = existing.id {
            db::bump_fact_duplicate(&conn, existing_id, fact.context_reason.as_deref())?;
            if let Some(refreshed) = db::get_fact_by_id(&conn, existing_id)? {
                return Ok(refreshed);
            }
        }
        return Ok(existing);
    }

    let row_id = db::insert_fact(&conn, &fact)?;
    fact.id = Some(row_id);

    Ok(fact)
}
