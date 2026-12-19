use rusqlite::{params, Connection, Result};
use std::fs;
use std::path::Path;

use crate::config;
use crate::models::{
    ConsolidationAudit, FactCategory, MemoryFact, ParseEnumError, PendingTurn, SessionCursor,
};
use crate::time_util;

pub const BASELINE_VERSION: &str = "001_1_0_0rc3_baseline";
pub const V2_PENDING_TURNS_VERSION: &str = "002_v2_pending_turns";
pub const PENDING_TURNS_WINDOW_SECS: i64 = 24 * 60 * 60;
pub const BASELINE_SCHEMA_SQL: &str = include_str!("../schema.sql");

const V2_MIGRATION_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS pending_turns (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id TEXT NOT NULL,
    agent TEXT NOT NULL,
    content TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_pending_turns_created_at ON pending_turns(created_at);

CREATE TABLE IF NOT EXISTS session_cursors (
    session_id TEXT PRIMARY KEY,
    agent TEXT NOT NULL,
    transcript_path TEXT NOT NULL,
    last_line INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);
"#;

/// Open a SQLite connection with standard WAL mode, busy timeout, and foreign keys.
pub fn get_connection(db_path: Option<&Path>) -> Result<Connection> {
    let target = match db_path {
        Some(p) => p.to_path_buf(),
        None => config::get_db_path(),
    };

    if let Some(parent) = target.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let conn = Connection::open(&target)?;
    conn.busy_timeout(std::time::Duration::from_millis(5000))?;
    conn.execute("PRAGMA foreign_keys = ON;", [])?;
    let _ = conn.execute("PRAGMA journal_mode = WAL;", []);
    Ok(conn)
}

/// Initialize the database, execute baseline schema, and record migrations.
pub fn init_db(db_path: Option<&Path>) -> Result<Connection> {
    let _ = config::ensure_directories();
    let conn = get_connection(db_path)?;
    run_migrations(&conn)?;
    Ok(conn)
}

/// Run embedded schema migrations sequentially.
pub fn run_migrations(conn: &Connection) -> Result<()> {
    // 1. Ensure schema_migrations table exists
    conn.execute(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version TEXT PRIMARY KEY,
            applied_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
        );",
        [],
    )?;

    // 2. Check if baseline applied
    let mut stmt = conn.prepare("SELECT 1 FROM schema_migrations WHERE version = ?")?;
    let baseline_applied = stmt.exists([BASELINE_VERSION])?;

    if !baseline_applied {
        // Execute baseline SQL script
        conn.execute_batch(BASELINE_SCHEMA_SQL)?;
        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations (version) VALUES (?)",
            [BASELINE_VERSION],
        )?;
    } else {
        // Backward compatibility: ensure is_consolidated column exists if table predated it
        let mut pragma_stmt = conn.prepare("PRAGMA table_info(memory_facts);")?;
        let rows = pragma_stmt.query_map([], |row| row.get::<_, String>(1))?;
        let mut has_is_consolidated = false;
        let mut has_memory_facts = false;
        for col_name in rows.flatten() {
            has_memory_facts = true;
            if col_name == "is_consolidated" {
                has_is_consolidated = true;
                break;
            }
        }
        if has_memory_facts && !has_is_consolidated {
            conn.execute(
                "ALTER TABLE memory_facts ADD COLUMN is_consolidated INTEGER DEFAULT 0;",
                [],
            )?;
        }
    }

    // 3. Apply v2.0 pending_turns + session_cursors migration
    let mut v2_stmt = conn.prepare("SELECT 1 FROM schema_migrations WHERE version = ?")?;
    let v2_applied = v2_stmt.exists([V2_PENDING_TURNS_VERSION])?;
    if !v2_applied {
        conn.execute_batch(V2_MIGRATION_SQL)?;
        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations (version) VALUES (?)",
            [V2_PENDING_TURNS_VERSION],
        )?;
    }

    Ok(())
}

/// Insert or update a session record.
pub fn insert_session(
    conn: &Connection,
    session_id: &str,
    source: &str,
    raw_path: &str,
) -> Result<()> {
    conn.execute(
        "INSERT INTO sessions (id, source, raw_path)
         VALUES (?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET raw_path=excluded.raw_path;",
        params![session_id, source, raw_path],
    )?;
    // 3. Apply v2.0 pending_turns + session_cursors migration
    let mut v2_stmt = conn.prepare("SELECT 1 FROM schema_migrations WHERE version = ?")?;
    let v2_applied = v2_stmt.exists([V2_PENDING_TURNS_VERSION])?;
    if !v2_applied {
        conn.execute_batch(V2_MIGRATION_SQL)?;
        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations (version) VALUES (?)",
            [V2_PENDING_TURNS_VERSION],
        )?;
    }

    Ok(())
}

/// Insert a memory fact into the database, returning its new row id.
pub fn insert_fact(conn: &Connection, fact: &MemoryFact) -> Result<i64> {
    conn.execute(
        "INSERT INTO memory_facts (
            session_id, category, scope, rule_statement,
            context_reason, confidence, status, is_consolidated, superseded_by
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?);",
        params![
            fact.session_id,
            fact.category.as_str(),
            fact.scope,
            fact.rule_statement,
            fact.context_reason,
            fact.confidence,
            fact.status.as_str(),
            fact.is_consolidated,
            fact.superseded_by,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Mark an older fact as superseded by a newer fact.
pub fn supersede_fact(conn: &Connection, old_fact_id: i64, new_fact_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE memory_facts
         SET status = 'superseded', superseded_by = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ?;",
        params![new_fact_id, old_fact_id],
    )?;
    // 3. Apply v2.0 pending_turns + session_cursors migration
    let mut v2_stmt = conn.prepare("SELECT 1 FROM schema_migrations WHERE version = ?")?;
    let v2_applied = v2_stmt.exists([V2_PENDING_TURNS_VERSION])?;
    if !v2_applied {
        conn.execute_batch(V2_MIGRATION_SQL)?;
        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations (version) VALUES (?)",
            [V2_PENDING_TURNS_VERSION],
        )?;
    }

    Ok(())
}

/// Fetch pending (unconsolidated, active/user_verified) facts.
pub fn get_pending_facts(conn: &Connection, scope: Option<&str>) -> Result<Vec<MemoryFact>> {
    let mut query = "SELECT id, session_id, category, scope, rule_statement, context_reason, \
                     confidence, status, is_consolidated, superseded_by, created_at, updated_at \
                     FROM memory_facts \
                     WHERE is_consolidated = 0 AND status IN ('active', 'user_verified')"
        .to_string();

    let mut facts = Vec::new();
    if let Some(s) = scope {
        query.push_str(" AND (scope = ?1 OR scope = 'global') ORDER BY id ASC;");
        let mut stmt = conn.prepare(&query)?;
        let rows = stmt.query_map(params![s], row_to_fact)?;
        for r in rows {
            facts.push(r?);
        }
    } else {
        query.push_str(" ORDER BY id ASC;");
        let mut stmt = conn.prepare(&query)?;
        let rows = stmt.query_map([], row_to_fact)?;
        for r in rows {
            facts.push(r?);
        }
    }

    Ok(facts)
}

/// Fetch all active facts (active/user_verified).
pub fn get_active_facts(conn: &Connection, scope: Option<&str>) -> Result<Vec<MemoryFact>> {
    let mut query = "SELECT id, session_id, category, scope, rule_statement, context_reason, \
                     confidence, status, is_consolidated, superseded_by, created_at, updated_at \
                     FROM memory_facts \
                     WHERE status IN ('active', 'user_verified')"
        .to_string();

    let mut facts = Vec::new();
    if let Some(s) = scope {
        query.push_str(" AND (scope = ?1 OR scope = 'global') ORDER BY id ASC;");
        let mut stmt = conn.prepare(&query)?;
        let rows = stmt.query_map(params![s], row_to_fact)?;
        for r in rows {
            facts.push(r?);
        }
    } else {
        query.push_str(" ORDER BY id ASC;");
        let mut stmt = conn.prepare(&query)?;
        let rows = stmt.query_map([], row_to_fact)?;
        for r in rows {
            facts.push(r?);
        }
    }

    Ok(facts)
}

/// Mark an array of fact IDs as consolidated.
pub fn mark_facts_consolidated(conn: &Connection, fact_ids: &[i64]) -> Result<usize> {
    if fact_ids.is_empty() {
        return Ok(0);
    }

    let placeholders = fact_ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    let sql = format!(
        "UPDATE memory_facts \
         SET is_consolidated = 1, updated_at = CURRENT_TIMESTAMP \
         WHERE id IN ({});",
        placeholders
    );

    let params_from_iter = rusqlite::params_from_iter(fact_ids.iter());
    let affected = conn.execute(&sql, params_from_iter)?;
    Ok(affected)
}

/// Record a consolidation audit entry.
pub fn record_consolidation_audit(conn: &Connection, audit: &ConsolidationAudit) -> Result<i64> {
    conn.execute(
        "INSERT INTO consolidations (engine_type, facts_processed, facts_superseded, summary_of_changes)
         VALUES (?, ?, ?, ?);",
        params![
            audit.engine_type,
            audit.facts_processed,
            audit.facts_superseded,
            audit.summary_of_changes,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Fetch a single fact by ID.
pub fn get_fact_by_id(conn: &Connection, id: i64) -> Result<Option<MemoryFact>> {
    let mut stmt = conn.prepare(
        "SELECT id, session_id, category, scope, rule_statement, context_reason, \
                confidence, status, is_consolidated, superseded_by, created_at, updated_at \
         FROM memory_facts WHERE id = ?1;",
    )?;
    let mut rows = stmt.query_map(params![id], row_to_fact)?;
    match rows.next() {
        Some(r) => Ok(Some(r?)),
        None => Ok(None),
    }
}

/// List facts with optional status, category, and scope filters.
/// When `status_filter` is None, defaults to live facts (`active` and `user_verified`).
/// Pass `Some("all")` to return all statuses.
pub fn list_facts(
    conn: &Connection,
    status_filter: Option<&str>,
    category_filter: Option<&str>,
    scope_filter: Option<&str>,
) -> Result<Vec<MemoryFact>> {
    let mut sql = "SELECT id, session_id, category, scope, rule_statement, context_reason, \
                   confidence, status, is_consolidated, superseded_by, created_at, updated_at \
                   FROM memory_facts WHERE 1=1"
        .to_string();
    let mut bind_values: Vec<String> = Vec::new();

    match status_filter.map(|s| s.trim().to_lowercase()).as_deref() {
        None => {
            sql.push_str(" AND status IN ('active', 'user_verified')");
        }
        Some("all") => {}
        Some(s) => {
            bind_values.push(s.to_string());
            sql.push_str(&format!(" AND status = ?{}", bind_values.len()));
        }
    }

    if let Some(cat) = category_filter.filter(|c| !c.trim().is_empty()) {
        bind_values.push(cat.trim().to_lowercase());
        sql.push_str(&format!(" AND category = ?{}", bind_values.len()));
    }

    if let Some(sc) = scope_filter.filter(|s| !s.trim().is_empty()) {
        bind_values.push(sc.trim().to_string());
        sql.push_str(&format!(" AND scope = ?{}", bind_values.len()));
    }

    sql.push_str(" ORDER BY id ASC;");
    let mut stmt = conn.prepare(&sql)?;
    let params_iter = rusqlite::params_from_iter(bind_values.iter());
    let rows = stmt.query_map(params_iter, row_to_fact)?;
    let mut facts = Vec::new();
    for r in rows {
        facts.push(r?);
    }
    Ok(facts)
}

/// Search facts by case-insensitive substring match on `rule_statement` or `context_reason`.
pub fn search_facts(conn: &Connection, query: &str) -> Result<Vec<MemoryFact>> {
    let escaped = query
        .trim()
        .to_lowercase()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let pattern = format!("%{}%", escaped);

    let mut stmt = conn.prepare(
        "SELECT id, session_id, category, scope, rule_statement, context_reason, \
                confidence, status, is_consolidated, superseded_by, created_at, updated_at \
         FROM memory_facts \
         WHERE LOWER(rule_statement) LIKE ?1 ESCAPE '\\' \
            OR LOWER(COALESCE(context_reason, '')) LIKE ?1 ESCAPE '\\' \
         ORDER BY id ASC;",
    )?;
    let rows = stmt.query_map(params![pattern], row_to_fact)?;
    let mut facts = Vec::new();
    for r in rows {
        facts.push(r?);
    }
    Ok(facts)
}

/// Normalize a rule statement for near-exact duplicate detection:
/// lowercase, collapse internal whitespace, and strip trailing sentence punctuation.
pub fn normalize_rule_key(statement: &str) -> String {
    let collapsed = statement.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
        .to_lowercase()
        .trim_end_matches(['.', '!', ';'])
        .trim()
        .to_string()
}

/// Find an existing live (`active` or `user_verified`) fact matching `(category, normalized rule_statement)`
/// in the given `scope` (or in `global` when `scope != "global"`).
pub fn find_duplicate_active_fact(
    conn: &Connection,
    category: FactCategory,
    scope: &str,
    rule_statement: &str,
) -> Result<Option<MemoryFact>> {
    let target_key = normalize_rule_key(rule_statement);
    let mut stmt = conn.prepare(
        "SELECT id, session_id, category, scope, rule_statement, context_reason, \
                confidence, status, is_consolidated, superseded_by, created_at, updated_at \
         FROM memory_facts \
         WHERE status IN ('active', 'user_verified') \
           AND category = ?1 \
           AND (scope = ?2 OR scope = 'global') \
         ORDER BY CASE WHEN scope = ?2 THEN 0 ELSE 1 END, id ASC;",
    )?;
    let rows = stmt.query_map(params![category.as_str(), scope], row_to_fact)?;
    for r in rows {
        let fact = r?;
        if normalize_rule_key(&fact.rule_statement) == target_key {
            return Ok(Some(fact));
        }
    }
    Ok(None)
}

/// Bump confidence and `updated_at` on a duplicate fact instead of inserting a duplicate row.
pub fn bump_fact_duplicate(conn: &Connection, id: i64, new_reason: Option<&str>) -> Result<()> {
    let clean_reason = new_reason.map(|s| s.trim()).filter(|s| !s.is_empty());
    conn.execute(
        "UPDATE memory_facts \
         SET confidence = MIN(1.0, confidence + 0.05), \
             context_reason = CASE \
                 WHEN (context_reason IS NULL OR TRIM(context_reason) = '') AND ?2 IS NOT NULL THEN ?2 \
                 ELSE context_reason \
             END, \
             updated_at = CURRENT_TIMESTAMP \
         WHERE id = ?1;",
        params![id, clean_reason],
    )?;
    // 3. Apply v2.0 pending_turns + session_cursors migration
    let mut v2_stmt = conn.prepare("SELECT 1 FROM schema_migrations WHERE version = ?")?;
    let v2_applied = v2_stmt.exists([V2_PENDING_TURNS_VERSION])?;
    if !v2_applied {
        conn.execute_batch(V2_MIGRATION_SQL)?;
        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations (version) VALUES (?)",
            [V2_PENDING_TURNS_VERSION],
        )?;
    }

    Ok(())
}

/// Edit fields of an existing fact. Returns number of rows updated.
pub fn edit_fact(
    conn: &Connection,
    id: i64,
    statement: Option<&str>,
    category: Option<FactCategory>,
    scope: Option<&str>,
    reason: Option<&str>,
) -> Result<usize> {
    let existing = match get_fact_by_id(conn, id)? {
        Some(f) => f,
        None => return Ok(0),
    };

    let new_stmt = statement
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(existing.rule_statement);
    let new_cat = category.unwrap_or(existing.category);
    let new_scope = scope
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(existing.scope);
    let new_reason = match reason {
        Some(r) => {
            let trimmed = r.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        None => existing.context_reason,
    };

    conn.execute(
        "UPDATE memory_facts \
         SET rule_statement = ?1, category = ?2, scope = ?3, context_reason = ?4, \
             updated_at = CURRENT_TIMESTAMP \
         WHERE id = ?5;",
        params![new_stmt, new_cat.as_str(), new_scope, new_reason, id],
    )
}

/// Promote a fact to `user_verified` with confidence 1.0.
pub fn verify_fact(conn: &Connection, id: i64) -> Result<usize> {
    conn.execute(
        "UPDATE memory_facts \
         SET status = 'user_verified', confidence = 1.0, updated_at = CURRENT_TIMESTAMP \
         WHERE id = ?1;",
        params![id],
    )
}

/// Delete a fact (hard delete by default, or soft-archive when `archive == true`).
pub fn delete_fact(conn: &Connection, id: i64, archive: bool) -> Result<usize> {
    if archive {
        conn.execute(
            "UPDATE memory_facts SET status = 'archived', updated_at = CURRENT_TIMESTAMP WHERE id = ?1;",
            params![id],
        )
    } else {
        conn.execute("DELETE FROM memory_facts WHERE id = ?1;", params![id])
    }
}

/// Auto-archive stale `active` facts older than `max_age_days` that are low-confidence (< 0.5)
/// or unconsolidated. Never archives `user_verified` facts.
pub fn archive_stale_facts(conn: &Connection, max_age_days: i64) -> Result<usize> {
    let modifier = format!("-{} days", max_age_days.max(1));
    conn.execute(
        "UPDATE memory_facts \
         SET status = 'archived', updated_at = CURRENT_TIMESTAMP \
         WHERE status = 'active' \
           AND updated_at <= datetime('now', ?1) \
           AND (confidence < 0.5 OR is_consolidated = 0);",
        params![modifier],
    )
}

/// Hard-delete facts by ID from `memory_facts` (as if they never happened).
pub fn hard_delete_facts(conn: &Connection, fact_ids: &[i64]) -> Result<usize> {
    if fact_ids.is_empty() {
        return Ok(0);
    }
    let placeholders = fact_ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    let sql = format!("DELETE FROM memory_facts WHERE id IN ({});", placeholders);
    conn.execute(&sql, rusqlite::params_from_iter(fact_ids.iter()))
}

/// Insert a single raw user message into `pending_turns`.
pub fn insert_pending_turn(
    conn: &Connection,
    session_id: &str,
    agent: &str,
    content: &str,
    created_at: Option<&str>,
) -> Result<i64> {
    let ts = created_at
        .map(ToOwned::to_owned)
        .unwrap_or_else(time_util::now_rfc3339_utc);
    conn.execute(
        "INSERT INTO pending_turns (session_id, agent, content, created_at) VALUES (?1, ?2, ?3, ?4);",
        params![session_id, agent, content, ts],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Insert multiple raw user messages into `pending_turns` inside a single transaction.
pub fn insert_pending_turns(
    conn: &mut Connection,
    session_id: &str,
    agent: &str,
    contents: &[String],
    created_at: Option<&str>,
) -> Result<usize> {
    if contents.is_empty() {
        return Ok(0);
    }
    let ts = created_at
        .map(ToOwned::to_owned)
        .unwrap_or_else(time_util::now_rfc3339_utc);
    let tx = conn.transaction()?;
    let mut inserted = 0usize;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO pending_turns (session_id, agent, content, created_at) VALUES (?1, ?2, ?3, ?4);",
        )?;
        for content in contents {
            let trimmed = content.trim();
            if trimmed.is_empty() {
                continue;
            }
            stmt.execute(params![session_id, agent, trimmed, ts])?;
            inserted += 1;
        }
    }
    tx.commit()?;
    Ok(inserted)
}

/// Fetch all staged user turns ordered oldest-first.
pub fn get_pending_turns(conn: &Connection) -> Result<Vec<PendingTurn>> {
    let mut stmt = conn.prepare(
        "SELECT id, session_id, agent, content, created_at FROM pending_turns ORDER BY id ASC;",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(PendingTurn {
            id: row.get("id")?,
            session_id: row.get("session_id")?,
            agent: row.get("agent")?,
            content: row.get("content")?,
            created_at: row.get("created_at")?,
        })
    })?;
    let mut turns = Vec::new();
    for r in rows {
        turns.push(r?);
    }
    Ok(turns)
}

/// Purge `pending_turns` older than `max_age_secs` relative to `now_unix` (default: 24h).
pub fn purge_stale_pending_turns_at(
    conn: &Connection,
    max_age_secs: i64,
    now_unix: i64,
) -> Result<usize> {
    let cutoff = time_util::format_rfc3339_utc(now_unix - max_age_secs.max(0));
    conn.execute(
        "DELETE FROM pending_turns WHERE datetime(created_at) < datetime(?1);",
        params![cutoff],
    )
}

/// Purge `pending_turns` older than `max_age_secs` using current UTC clock.
pub fn purge_stale_pending_turns(conn: &Connection, max_age_secs: i64) -> Result<usize> {
    purge_stale_pending_turns_at(conn, max_age_secs, time_util::now_unix_secs())
}

/// Delete specific processed `pending_turns` rows by ID.
pub fn delete_pending_turns_by_ids(conn: &Connection, turn_ids: &[i64]) -> Result<usize> {
    if turn_ids.is_empty() {
        return Ok(0);
    }
    let placeholders = turn_ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    let sql = format!("DELETE FROM pending_turns WHERE id IN ({});", placeholders);
    conn.execute(&sql, rusqlite::params_from_iter(turn_ids.iter()))
}

/// Retrieve the stored transcript read cursor for `session_id`.
pub fn get_session_cursor(conn: &Connection, session_id: &str) -> Result<Option<SessionCursor>> {
    let mut stmt = conn.prepare(
        "SELECT session_id, agent, transcript_path, last_line, updated_at \
         FROM session_cursors WHERE session_id = ?1;",
    )?;
    let mut rows = stmt.query_map(params![session_id], |row| {
        let last_line_i64: i64 = row.get("last_line")?;
        Ok(SessionCursor {
            session_id: row.get("session_id")?,
            agent: row.get("agent")?,
            transcript_path: row.get("transcript_path")?,
            last_line: last_line_i64.max(0) as usize,
            updated_at: row.get("updated_at")?,
        })
    })?;
    match rows.next() {
        Some(r) => Ok(Some(r?)),
        None => Ok(None),
    }
}

/// Insert or update a transcript read cursor for `session_id`.
pub fn upsert_session_cursor(
    conn: &Connection,
    session_id: &str,
    agent: &str,
    transcript_path: &str,
    last_line: usize,
) -> Result<()> {
    let now = time_util::now_rfc3339_utc();
    conn.execute(
        "INSERT INTO session_cursors (session_id, agent, transcript_path, last_line, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT(session_id) DO UPDATE SET \
             agent = excluded.agent, \
             transcript_path = excluded.transcript_path, \
             last_line = excluded.last_line, \
             updated_at = excluded.updated_at;",
        params![session_id, agent, transcript_path, last_line as i64, now],
    )?;
    Ok(())
}

/// Returns the most recent timestamp across `pending_turns`, `memory_facts`, and `consolidations`,
/// normalized as SQLite UTC `YYYY-MM-DD HH:MM:SS` if any row exists.
pub fn get_last_activity_timestamp(conn: &Connection) -> Result<Option<String>> {
    conn.query_row(
        "SELECT MAX(ts) FROM (
            SELECT MAX(datetime(created_at)) AS ts FROM pending_turns
            UNION ALL
            SELECT MAX(datetime(updated_at)) AS ts FROM memory_facts
            UNION ALL
            SELECT MAX(datetime(consolidated_at)) AS ts FROM consolidations
        );",
        [],
        |row| row.get::<_, Option<String>>(0),
    )
}

fn row_to_fact(row: &rusqlite::Row) -> Result<MemoryFact> {
    let category_str: String = row.get("category")?;
    let status_str: String = row.get("status")?;

    let category = category_str.parse().map_err(|e: ParseEnumError| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
    })?;

    let status = status_str.parse().map_err(|e: ParseEnumError| {
        rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, Box::new(e))
    })?;

    Ok(MemoryFact {
        id: row.get("id")?,
        session_id: row.get("session_id")?,
        category,
        scope: row.get("scope")?,
        rule_statement: row.get("rule_statement")?,
        context_reason: row.get("context_reason")?,
        confidence: row.get("confidence")?,
        status,
        is_consolidated: row.get::<_, Option<i64>>("is_consolidated")?.unwrap_or(0),
        superseded_by: row.get("superseded_by")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::FactStatus;

    #[test]
    fn test_normalize_rule_key_and_cross_scope_dedup() {
        assert_eq!(
            normalize_rule_key("  Always   check .env.  "),
            "always check .env"
        );
        let conn = Connection::open_in_memory().unwrap();
        run_migrations(&conn).unwrap();
        let mut f = MemoryFact::new(
            FactCategory::DefensiveHeuristic,
            "Always verify .env is in .gitignore before commit",
        );
        f.scope = "global".to_string();
        f.status = FactStatus::Active;
        insert_fact(&conn, &f).unwrap();

        let dup = find_duplicate_active_fact(
            &conn,
            FactCategory::DefensiveHeuristic,
            "security",
            "Always verify .env  is in .gitignore before commit.",
        )
        .unwrap();
        assert!(dup.is_some());
    }

    #[test]
    fn test_pending_turns_one_day_purge_and_cursor() {
        let conn = Connection::open_in_memory().unwrap();
        run_migrations(&conn).unwrap();

        let now = 1_760_000_000i64;
        let old_ts = time_util::format_rfc3339_utc(now - PENDING_TURNS_WINDOW_SECS - 60);
        let fresh_ts = time_util::format_rfc3339_utc(now - 3600);

        insert_pending_turn(&conn, "s1", "antigravity", "old turn", Some(&old_ts)).unwrap();
        let fresh_id =
            insert_pending_turn(&conn, "s1", "antigravity", "fresh turn", Some(&fresh_ts)).unwrap();

        let purged = purge_stale_pending_turns_at(&conn, PENDING_TURNS_WINDOW_SECS, now).unwrap();
        assert_eq!(purged, 1);

        let remaining = get_pending_turns(&conn).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, fresh_id);
        assert_eq!(remaining[0].content, "fresh turn");

        let deleted = delete_pending_turns_by_ids(&conn, &[fresh_id]).unwrap();
        assert_eq!(deleted, 1);
        assert!(get_pending_turns(&conn).unwrap().is_empty());

        upsert_session_cursor(&conn, "s1", "antigravity", "/tmp/t.jsonl", 42).unwrap();
        let cur = get_session_cursor(&conn, "s1").unwrap().unwrap();
        assert_eq!(cur.last_line, 42);
        assert_eq!(cur.agent, "antigravity");
    }

    #[test]
    fn test_hard_delete_facts_removes_rows_completely() {
        let conn = Connection::open_in_memory().unwrap();
        run_migrations(&conn).unwrap();
        let id1 = insert_fact(
            &conn,
            &MemoryFact::new(FactCategory::UserPreference, "Use A"),
        )
        .unwrap();
        let id2 = insert_fact(
            &conn,
            &MemoryFact::new(FactCategory::UserPreference, "Use B"),
        )
        .unwrap();

        let deleted = hard_delete_facts(&conn, &[id1]).unwrap();
        assert_eq!(deleted, 1);
        assert!(get_fact_by_id(&conn, id1).unwrap().is_none());
        assert!(get_fact_by_id(&conn, id2).unwrap().is_some());
    }
}
