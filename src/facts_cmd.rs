use std::str::FromStr;

use crate::cli::FactsAction;
use crate::db;
use crate::models::FactCategory;
use crate::renderer;

pub fn handle_facts_command(action: FactsAction) -> Result<(), Box<dyn std::error::Error>> {
    let conn = db::get_connection(None)?;
    match action {
        FactsAction::List {
            status,
            category,
            scope,
            json,
        } => {
            if let Some(ref st) = status {
                let lower = st.trim().to_lowercase();
                if !matches!(
                    lower.as_str(),
                    "active" | "superseded" | "archived" | "user_verified" | "all"
                ) {
                    eprintln!(
                        "[-] Invalid status '{}'. Must be one of: active, superseded, archived, user_verified, all.",
                        st
                    );
                    std::process::exit(1);
                }
            }
            if let Some(ref cat) = category {
                if FactCategory::from_str(cat).is_err() {
                    eprintln!(
                        "[-] Invalid category '{}'. Valid categories: defensive_heuristic, user_preference, technical_decision, mistake_correction, project_gotcha.",
                        cat
                    );
                    std::process::exit(1);
                }
            }
            let facts = db::list_facts(
                &conn,
                status.as_deref(),
                category.as_deref(),
                scope.as_deref(),
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&facts)?);
            } else if facts.is_empty() {
                println!("No matching facts found.");
            } else {
                for f in &facts {
                    let id_str = f.id.map(|i| format!("#{}", i)).unwrap_or_default();
                    println!(
                        "{} [{}] [{}] ({}) (conf: {:.2}): {}",
                        id_str,
                        f.status.as_str(),
                        f.category.as_str(),
                        f.scope,
                        f.confidence,
                        f.rule_statement
                    );
                }
            }
        }

        FactsAction::Search { query, json } => {
            let facts = db::search_facts(&conn, &query)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&facts)?);
            } else if facts.is_empty() {
                println!("No facts matching '{}'.", query);
            } else {
                for f in &facts {
                    let id_str = f.id.map(|i| format!("#{}", i)).unwrap_or_default();
                    println!(
                        "{} [{}] [{}] ({}): {}",
                        id_str,
                        f.status.as_str(),
                        f.category.as_str(),
                        f.scope,
                        f.rule_statement
                    );
                }
            }
        }

        FactsAction::Delete { id, archive } => {
            let affected = db::delete_fact(&conn, id, archive)?;
            if affected == 0 {
                eprintln!("[-] Fact #{} not found.", id);
                std::process::exit(1);
            }
            let _ = renderer::rebuild_master_experience(None, None)?;
            if archive {
                println!("[✓] Archived fact #{} and rebuilt EXPERIENCE.md.", id);
            } else {
                println!("[✓] Deleted fact #{} and rebuilt EXPERIENCE.md.", id);
            }
        }

        FactsAction::Edit {
            id,
            statement,
            category,
            scope,
            reason,
        } => {
            let parsed_cat = match category {
                Some(ref c) => match FactCategory::from_str(c) {
                    Ok(fc) => Some(fc),
                    Err(e) => {
                        eprintln!("[-] Invalid category: {}", e);
                        std::process::exit(1);
                    }
                },
                None => None,
            };
            if statement.is_none() && parsed_cat.is_none() && scope.is_none() && reason.is_none() {
                eprintln!(
                    "[-] Provide at least one field to edit (--statement, --category, --scope, --reason)."
                );
                std::process::exit(1);
            }
            let affected = db::edit_fact(
                &conn,
                id,
                statement.as_deref(),
                parsed_cat,
                scope.as_deref(),
                reason.as_deref(),
            )?;
            if affected == 0 {
                eprintln!("[-] Fact #{} not found.", id);
                std::process::exit(1);
            }
            let _ = renderer::rebuild_master_experience(None, None)?;
            println!("[✓] Updated fact #{} and rebuilt EXPERIENCE.md.", id);
        }

        FactsAction::Verify { id } => {
            let affected = db::verify_fact(&conn, id)?;
            if affected == 0 {
                eprintln!("[-] Fact #{} not found.", id);
                std::process::exit(1);
            }
            let _ = renderer::rebuild_master_experience(None, None)?;
            println!(
                "[✓] Verified fact #{} (user_verified) and rebuilt EXPERIENCE.md.",
                id
            );
        }

        FactsAction::Supersede { old_id, new_id } => {
            if old_id == new_id {
                eprintln!("[-] old_id and new_id cannot be the same (#{}).", old_id);
                std::process::exit(1);
            }
            if db::get_fact_by_id(&conn, old_id)?.is_none() {
                eprintln!("[-] Fact #{} not found.", old_id);
                std::process::exit(1);
            }
            if db::get_fact_by_id(&conn, new_id)?.is_none() {
                eprintln!("[-] Replacement fact #{} not found.", new_id);
                std::process::exit(1);
            }
            db::supersede_fact(&conn, old_id, new_id)?;
            let _ = renderer::rebuild_master_experience(None, None)?;
            println!(
                "[✓] Marked fact #{} as superseded by #{} and rebuilt EXPERIENCE.md.",
                old_id, new_id
            );
        }
    }

    Ok(())
}
