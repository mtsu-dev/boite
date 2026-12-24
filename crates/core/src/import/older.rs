//! What the journals of older Boites lack. Since version 27 columns and tables were only added, each with a value that
//! says nothing: here the same values stand in, in views that hide the tables of that journal, which stays as it is.

use crate::error::Result;
use rusqlite::Connection;
use std::collections::HashSet;

/// The tables of the old journal that are read, with the columns that not every journal has and what stands in for each.
const LATER: [(&str, &[(&str, &str)]); 41] = [
    ("events", &[("id", "NULL"), ("thread_id", "NULL"), ("ts", "NULL"), ("type", "NULL"), ("payload", "NULL")]),
    ("projects", &[("archived", "0"), ("worktree_default", "0"), ("removed_at", "NULL")]),
    (
        "threads",
        &[
            ("parent_thread_id", "NULL"),
            ("fork_origin", "NULL"),
            ("speed", "NULL"),
            ("context_mode", "NULL"),
            ("prompt_cache", "NULL"),
            ("worktree_start", "NULL"),
            ("agent_session_id", "NULL"),
            ("incognito", "0"),
            ("team_id", "NULL"),
            ("debate_id", "NULL"),
            ("title_state", "NULL"),
            ("done_at", "NULL"),
            ("agent_done_at", "NULL"),
            ("archived_at", "NULL"),
            ("interruption_read_at", "NULL"),
            ("first_unread_message_id", "NULL"),
        ],
    ),
    (
        "turns",
        &[
            ("checkpoint", "NULL"),
            ("queue_hold", "NULL"),
            ("switched", "NULL"),
            ("quiet", "0"),
            (
                "stop_requested",
                "EXISTS (SELECT 1 FROM settings WHERE key = 'turn-user-stop:' || id AND value = 'true')",
            ),
            ("waited", "NULL"),
            ("waiting_since", "NULL"),
        ],
    ),
    ("turn_requests", &[("thread_id", "NULL"), ("request_id", "NULL"), ("turn_id", "NULL")]),
    ("streaming_parts", &[("message_id", "NULL"), ("part_index", "NULL"), ("json", "NULL")]),
    (
        "part_blobs",
        &[("message_id", "NULL"), ("part_index", "NULL"), ("field", "NULL"), ("data", "NULL"), ("codec", "0")],
    ),
    ("message_compactions", &[("message_id", "NULL"), ("thread_id", "NULL"), ("count", "0")]),
    ("background_observations", &[("thread_id", "NULL"), ("payload", "NULL")]),
    ("pending_questions", &[("thread_id", "NULL"), ("payload", "NULL")]),
    ("sessions", &[("role", "'device'")]),
    ("thread_deletions", &[("thread_id", "NULL"), ("root_id", "thread_id"), ("archived", "0"), ("deleted_at", "0")]),
    ("agent_entities", &[("kind", "NULL"), ("id", "NULL"), ("data", "NULL")]),
    ("agent_requests", &[("actor", "NULL"), ("request_id", "NULL")]),
    (
        "removed_turn_usage",
        &[("finished_at", "NULL"), ("provider_id", "NULL"), ("model", "NULL"), ("usage", "NULL"), ("unsure", "1")],
    ),
    ("delegated_agents", &[("thread_id", "NULL"), ("root_id", "NULL"), ("profile_id", "NULL"), ("task", "NULL")]),
    (
        "delegation_messages",
        &[
            ("root_id", "NULL"),
            ("recipient_id", "data ->> '$.to.threadId'"),
            ("status", "NULL"),
            ("created_at", "NULL"),
            ("data", "NULL"),
        ],
    ),
    (
        "coordination_letters",
        &[("thread_id", "NULL"), ("direction", "NULL"), ("status", "NULL"), ("created_at", "NULL"), ("data", "NULL")],
    ),
    (
        "contact_messages",
        &[
            ("seq", "NULL"),
            ("peer", "NULL"),
            ("id", "NULL"),
            ("direction", "NULL"),
            ("text", "NULL"),
            ("at", "NULL"),
            ("status", "NULL"),
            ("unread", "NULL"),
            ("chat", "NULL"),
        ],
    ),
    ("contact_chat_wakes", &[("seq", "NULL")]),
    (
        "contact_chat_work",
        &[("seq", "NULL"), ("outcome", "NULL"), ("project", "NULL"), ("brief", "NULL"), ("threadId", "NULL")],
    ),
    ("contact_route_letters", &[("mailbox", "NULL"), ("direction", "NULL"), ("data", "NULL")]),
    ("shared_projects", &[("contact_id", "NULL"), ("project_id", "NULL"), ("data", "NULL")]),
    ("shared_project_outbox", &[("id", "NULL"), ("association_id", "NULL"), ("data", "NULL")]),
    ("shared_project_receipts", &[("actor", "NULL"), ("request_id", "NULL"), ("data", "NULL")]),
    ("shared_compute_jobs", &[("role", "NULL"), ("worker_id", "NULL"), ("data", "NULL")]),
    ("shared_access_events", &[("sequence", "NULL"), ("id", "NULL"), ("data", "NULL")]),
    ("shared_file_overrides", &[("data", "NULL")]),
    ("shared_review_config", &[("association_id", "NULL"), ("data", "NULL")]),
    ("shared_review_work", &[("event_id", "NULL"), ("authority", "NULL"), ("state", "NULL"), ("verdict_id", "NULL")]),
    ("shared_review_verdicts", &[("data", "NULL")]),
    ("workflow_runs", &[("root_id", "NULL"), ("status", "NULL"), ("data", "NULL")]),
    ("workflow_steps", &[("thread_id", "NULL"), ("run_id", "NULL"), ("step_key", "NULL")]),
    ("workflow_templates", &[("project_id", "NULL"), ("data", "NULL")]),
    ("debates", &[("id", "NULL"), ("parent_thread_id", "NULL"), ("data", "NULL"), ("created_at", "NULL")]),
    ("debate_children", &[("thread_id", "NULL"), ("debate_id", "NULL")]),
    (
        "debate_posts",
        &[
            ("debate_id", "NULL"),
            ("seq", "NULL"),
            ("id", "NULL"),
            ("round", "NULL"),
            ("author", "NULL"),
            ("text", "NULL"),
            ("to_id", "NULL"),
            ("in_reply_to", "NULL"),
            ("created_at", "NULL"),
        ],
    ),
    (
        "composer_records",
        &[("section", "NULL"), ("id", "NULL"), ("revision", "NULL"), ("updated_at", "NULL"), ("value", "NULL")],
    ),
    ("window_allowlist", &[("project_id", "NULL"), ("path", "NULL"), ("process", "NULL"), ("added_at", "NULL")]),
    ("composer_assets", &[("id", "NULL"), ("attachment", "NULL")]),
    (
        "whips",
        &[
            ("at", "NULL"),
            ("thread_id", "NULL"),
            ("title", "NULL"),
            ("project_id", "NULL"),
            ("provider_id", "NULL"),
            ("model", "NULL"),
        ],
    ),
];

pub fn complete(db: &Connection) -> Result<()> {
    let mut known = db.prepare("SELECT name FROM pragma_table_info(?1)")?;
    for (table, later) in LATER {
        let there = known.query_map([table], |row| row.get(0))?.collect::<Result<HashSet<String>, _>>()?;
        if there.is_empty() {
            let columns = later.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ");
            db.execute_batch(&format!("CREATE TEMP TABLE {table} ({columns})"))?;
            continue;
        }
        let lacks = later.iter().filter(|(name, _)| !there.contains(*name));
        let lacks = lacks.map(|(name, instead)| format!(", {instead} AS {name}")).collect::<String>();
        if !lacks.is_empty() {
            let sql = format!("CREATE TEMP VIEW {table} AS SELECT rowid, *{lacks} FROM main.{table}");
            db.execute_batch(&sql)?;
        }
    }
    Ok(())
}
