//! Schema migrations. The statements are the ones of the Go implementation
//! (`internal/storage/postgres/postgres.go`), kept verbatim so both
//! implementations create and accept the same schema (specs 2.2.2, 7.5.0).

use std::time::Duration;

use sqlx::PgPool;

use crate::error::{Error, Result};
use crate::rows::trusted;

const LOCK_WAIT: &str = "200ms";
const ATTEMPTS: u32 = 30;
const PAUSE: Duration = Duration::from_millis(100);
const LOCK_NOT_AVAILABLE: &str = "55P03";
const DEADLOCK_DETECTED: &str = "40P01";

/// Key of the advisory lock that serialises migrations across processes.
const MIGRATION_LOCK_KEY: i64 = 0x0066_6f72_6765_6278;

/// Ordered, idempotent migration statements.
pub const MIGRATIONS: &[&str] = &[
    "CREATE EXTENSION IF NOT EXISTS vector",
    // --- Core storage tables ---
    "CREATE TABLE IF NOT EXISTS tasks (
			id TEXT PRIMARY KEY,
			status TEXT NOT NULL DEFAULT 'pending',
			prompt TEXT NOT NULL,
			result TEXT,
			provider TEXT,
			model TEXT,
			user_id TEXT,
			session_id TEXT,
			cost DOUBLE PRECISION DEFAULT 0,
			tokens_in INTEGER DEFAULT 0,
			tokens_out INTEGER DEFAULT 0,
			error TEXT,
			created_at TIMESTAMPTZ NOT NULL,
			started_at TIMESTAMPTZ,
			completed_at TIMESTAMPTZ
		)",
    "CREATE INDEX IF NOT EXISTS idx_tasks_user ON tasks(user_id)",
    "CREATE INDEX IF NOT EXISTS idx_tasks_status ON tasks(status)",
    "CREATE TABLE IF NOT EXISTS sessions (
			id TEXT PRIMARY KEY,
			user_id TEXT NOT NULL,
			provider TEXT,
			model TEXT,
			created_at TIMESTAMPTZ NOT NULL,
			updated_at TIMESTAMPTZ NOT NULL
		)",
    "CREATE TABLE IF NOT EXISTS messages (
			id TEXT PRIMARY KEY,
			session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
			role TEXT NOT NULL,
			content TEXT,
			tool_calls TEXT,
			tool_results TEXT,
			created_at TIMESTAMPTZ NOT NULL
		)",
    "CREATE INDEX IF NOT EXISTS idx_messages_session ON messages(session_id)",
    "CREATE TABLE IF NOT EXISTS audit_log (
			id TEXT PRIMARY KEY,
			timestamp TIMESTAMPTZ NOT NULL,
			user_id TEXT,
			task_id TEXT,
			action TEXT NOT NULL,
			tool TEXT,
			decision TEXT NOT NULL,
			reason TEXT
		)",
    "CREATE INDEX IF NOT EXISTS idx_audit_user ON audit_log(user_id)",
    "CREATE INDEX IF NOT EXISTS idx_audit_task ON audit_log(task_id)",
    "CREATE TABLE IF NOT EXISTS users (
			id TEXT PRIMARY KEY,
			name TEXT NOT NULL,
			email TEXT UNIQUE,
			password_hash TEXT NOT NULL DEFAULT '',
			role TEXT NOT NULL DEFAULT 'viewer',
			team_ids TEXT,
			disabled BOOLEAN NOT NULL DEFAULT FALSE
		)",
    "CREATE TABLE IF NOT EXISTS automations (
			id TEXT PRIMARY KEY,
			name TEXT NOT NULL,
			description TEXT NOT NULL DEFAULT '',
			created_by TEXT NOT NULL,
			sharing TEXT NOT NULL DEFAULT 'personal',
			team_id TEXT,
			trigger_config TEXT NOT NULL DEFAULT '{}',
			nodes TEXT NOT NULL DEFAULT '[]',
			edges TEXT NOT NULL DEFAULT '[]',
			enabled BOOLEAN NOT NULL DEFAULT TRUE,
			created_at TIMESTAMPTZ NOT NULL,
			updated_at TIMESTAMPTZ NOT NULL
		)",
    "CREATE INDEX IF NOT EXISTS idx_automations_user ON automations(created_by)",
    "CREATE INDEX IF NOT EXISTS idx_automations_team ON automations(team_id)",
    "CREATE TABLE IF NOT EXISTS apps (
			id TEXT PRIMARY KEY,
			name TEXT NOT NULL,
			description TEXT NOT NULL DEFAULT '',
			created_by TEXT NOT NULL,
			sharing TEXT NOT NULL DEFAULT 'personal',
			team_id TEXT,
			status TEXT NOT NULL DEFAULT 'draft',
			tools TEXT NOT NULL DEFAULT '[]',
			config TEXT NOT NULL DEFAULT '{}',
			url TEXT NOT NULL DEFAULT '',
			enabled BOOLEAN NOT NULL DEFAULT TRUE,
			created_at TIMESTAMPTZ NOT NULL,
			updated_at TIMESTAMPTZ NOT NULL
		)",
    "CREATE INDEX IF NOT EXISTS idx_apps_user ON apps(created_by)",
    "CREATE INDEX IF NOT EXISTS idx_apps_team ON apps(team_id)",
    "CREATE TABLE IF NOT EXISTS providers (
			id TEXT PRIMARY KEY,
			type TEXT NOT NULL,
			name TEXT NOT NULL,
			config_encrypted TEXT NOT NULL,
			created_at TIMESTAMPTZ NOT NULL,
			updated_at TIMESTAMPTZ NOT NULL
		)",
    // Names are now derived from type (specs/3.1.2). Drop the legacy
    // per-row UNIQUE on name and enforce one row per type instead.
    "ALTER TABLE providers DROP CONSTRAINT IF EXISTS providers_name_key",
    "CREATE UNIQUE INDEX IF NOT EXISTS providers_type_unique ON providers(type)",
    "CREATE TABLE IF NOT EXISTS agents (
			id TEXT PRIMARY KEY,
			name TEXT NOT NULL,
			description TEXT NOT NULL DEFAULT '',
			system_prompt TEXT NOT NULL DEFAULT '',
			provider TEXT NOT NULL DEFAULT '',
			model TEXT NOT NULL DEFAULT '',
			tools TEXT NOT NULL DEFAULT '[]',
			sharing TEXT NOT NULL DEFAULT 'personal',
			team_id TEXT,
			created_by TEXT NOT NULL,
			created_at TIMESTAMPTZ NOT NULL,
			updated_at TIMESTAMPTZ NOT NULL
		)",
    "CREATE INDEX IF NOT EXISTS idx_agents_user ON agents(created_by)",
    "CREATE INDEX IF NOT EXISTS idx_agents_team ON agents(team_id)",
    "ALTER TABLE agents DROP COLUMN IF EXISTS role",
    // --- Brain tables ---
    "CREATE TABLE IF NOT EXISTS brains (
			id TEXT PRIMARY KEY,
			automation_id TEXT NOT NULL UNIQUE,
			embedding_provider TEXT NOT NULL DEFAULT '',
			embedding_model TEXT NOT NULL DEFAULT '',
			embedding_dimension INTEGER NOT NULL DEFAULT 0,
			created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
			updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
		)",
    "CREATE TABLE IF NOT EXISTS brain_files (
			id TEXT PRIMARY KEY,
			brain_id TEXT NOT NULL REFERENCES brains(id) ON DELETE CASCADE,
			title TEXT NOT NULL,
			content TEXT NOT NULL DEFAULT '',
			embedding vector,
			cluster_id INTEGER,
			created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
			updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
			created_by TEXT NOT NULL DEFAULT 'agent'
		)",
    "CREATE INDEX IF NOT EXISTS idx_brain_files_brain ON brain_files(brain_id)",
    "ALTER TABLE brain_files ADD COLUMN IF NOT EXISTS deleted_at TIMESTAMPTZ",
    "CREATE INDEX IF NOT EXISTS idx_brain_files_active ON brain_files(brain_id) WHERE deleted_at IS NULL",
    "CREATE TABLE IF NOT EXISTS brain_links (
			source_file_id TEXT NOT NULL REFERENCES brain_files(id) ON DELETE CASCADE,
			target_file_id TEXT NOT NULL REFERENCES brain_files(id) ON DELETE CASCADE,
			PRIMARY KEY (source_file_id, target_file_id)
		)",
    "CREATE TABLE IF NOT EXISTS brain_hashtags (
			file_id TEXT NOT NULL REFERENCES brain_files(id) ON DELETE CASCADE,
			tag TEXT NOT NULL,
			PRIMARY KEY (file_id, tag)
		)",
    "CREATE INDEX IF NOT EXISTS idx_brain_hashtags_tag ON brain_hashtags(tag)",
    "CREATE TABLE IF NOT EXISTS brain_graph (
			brain_id TEXT PRIMARY KEY REFERENCES brains(id) ON DELETE CASCADE,
			clusters JSONB NOT NULL DEFAULT '[]',
			nodes JSONB NOT NULL DEFAULT '[]',
			computed_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
		)",
    "CREATE TABLE IF NOT EXISTS dream_proposals (
			id TEXT PRIMARY KEY,
			brain_id TEXT NOT NULL REFERENCES brains(id) ON DELETE CASCADE,
			snapshot JSONB NOT NULL DEFAULT '{}',
			changes JSONB NOT NULL DEFAULT '[]',
			summary TEXT NOT NULL DEFAULT '',
			status TEXT NOT NULL DEFAULT 'pending',
			created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
			resolved_at TIMESTAMPTZ,
			resolved_by TEXT
		)",
    "CREATE INDEX IF NOT EXISTS idx_dream_proposals_brain ON dream_proposals(brain_id)",
    // --- Appended after the Go schema (specs 7.4.3.2) ---
    // Task tokens (fb-tasktoken, specs 14.3.6). Only the SHA-256 of a token is
    // stored, never the token.
    "CREATE TABLE IF NOT EXISTS task_tokens (
			token_hash TEXT PRIMARY KEY,
			user_id TEXT NOT NULL,
			task_id TEXT NOT NULL,
			created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
			expires_at TIMESTAMPTZ NOT NULL
		)",
    "CREATE INDEX IF NOT EXISTS idx_task_tokens_task ON task_tokens(task_id)",
    "CREATE INDEX IF NOT EXISTS idx_task_tokens_expires ON task_tokens(expires_at)",
    // Task claim (fb-engine, specs 14.3.3): which worker, since when, last
    // heartbeat. Heartbeats are judged by the database clock.
    "ALTER TABLE tasks ADD COLUMN IF NOT EXISTS claimed_by TEXT",
    "ALTER TABLE tasks ADD COLUMN IF NOT EXISTS claimed_at TIMESTAMPTZ",
    "ALTER TABLE tasks ADD COLUMN IF NOT EXISTS heartbeat_at TIMESTAMPTZ",
    "CREATE INDEX IF NOT EXISTS idx_tasks_heartbeat ON tasks(heartbeat_at) WHERE status = 'running'",
    // Step journal (fb-engine, specs 15.1.4, 15.2.0). Append-only: the crate
    // offers no update or delete of a row. `position` orders the steps of a
    // run; `started_position` links a finished row to the started row it
    // completes (specs 15.2.3, 15.2.5).
    "CREATE TABLE IF NOT EXISTS task_steps (
			task_id TEXT NOT NULL REFERENCES tasks(id),
			position BIGINT NOT NULL,
			step_type TEXT NOT NULL,
			status TEXT NOT NULL,
			parent_position BIGINT,
			started_position BIGINT,
			triggered_by TEXT NOT NULL,
			worker_id TEXT NOT NULL,
			started_at TIMESTAMPTZ NOT NULL,
			ended_at TIMESTAMPTZ,
			input JSONB NOT NULL DEFAULT '{}',
			output JSONB,
			tokens_in BIGINT NOT NULL DEFAULT 0,
			tokens_out BIGINT NOT NULL DEFAULT 0,
			cost DOUBLE PRECISION NOT NULL DEFAULT 0,
			PRIMARY KEY (task_id, position)
		)",
    // Human decisions waiting for an answer from any gateway replica
    // (fb-engine, specs 14.3.5).
    "CREATE TABLE IF NOT EXISTS task_approvals (
			id TEXT PRIMARY KEY,
			task_id TEXT NOT NULL,
			tool_call_id TEXT NOT NULL,
			tool TEXT NOT NULL,
			status TEXT NOT NULL DEFAULT 'pending',
			created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
			resolved_at TIMESTAMPTZ,
			resolved_by TEXT
		)",
    "CREATE INDEX IF NOT EXISTS idx_task_approvals_task ON task_approvals(task_id)",
    "CREATE TABLE IF NOT EXISTS projects (
			id TEXT PRIMARY KEY,
			name TEXT NOT NULL,
			repository TEXT NOT NULL UNIQUE,
			created_by TEXT NOT NULL,
			created_at TIMESTAMPTZ NOT NULL,
			updated_at TIMESTAMPTZ NOT NULL
		)",
    "CREATE TABLE IF NOT EXISTS factories (
			id TEXT PRIMARY KEY,
			project_id TEXT NOT NULL REFERENCES projects(id),
			name TEXT NOT NULL,
			created_by TEXT NOT NULL,
			created_at TIMESTAMPTZ NOT NULL,
			updated_at TIMESTAMPTZ NOT NULL
		)",
    "CREATE TABLE IF NOT EXISTS factory_lines (
			factory_id TEXT NOT NULL REFERENCES factories(id) ON DELETE CASCADE,
			automation_id TEXT NOT NULL,
			position INTEGER NOT NULL,
			PRIMARY KEY (factory_id, automation_id)
		)",
    "CREATE TABLE IF NOT EXISTS units_of_work (
			id TEXT PRIMARY KEY,
			project_id TEXT NOT NULL REFERENCES projects(id),
			title TEXT NOT NULL,
			request TEXT NOT NULL DEFAULT '',
			branch TEXT NOT NULL DEFAULT '',
			place TEXT NOT NULL,
			holder TEXT NOT NULL DEFAULT '',
			factory_id TEXT,
			line_id TEXT,
			node_id TEXT NOT NULL DEFAULT '',
			state TEXT NOT NULL DEFAULT '',
			reason TEXT NOT NULL DEFAULT '',
			created_by TEXT NOT NULL,
			created_at TIMESTAMPTZ NOT NULL,
			updated_at TIMESTAMPTZ NOT NULL,
			FOREIGN KEY (factory_id, line_id) REFERENCES factory_lines(factory_id, automation_id)
		)",
    "CREATE INDEX IF NOT EXISTS idx_units_of_work_holder ON units_of_work(holder) WHERE place = 'workbench'",
    "CREATE INDEX IF NOT EXISTS idx_units_of_work_factory ON units_of_work(factory_id) WHERE place = 'factory'",
    "CREATE TABLE IF NOT EXISTS unit_handoffs (
			seq BIGSERIAL PRIMARY KEY,
			id TEXT NOT NULL UNIQUE,
			unit_id TEXT NOT NULL REFERENCES units_of_work(id) ON DELETE CASCADE,
			direction TEXT NOT NULL,
			user_id TEXT NOT NULL,
			at TIMESTAMPTZ NOT NULL,
			factory_id TEXT NOT NULL DEFAULT '',
			line_id TEXT NOT NULL DEFAULT '',
			node_id TEXT NOT NULL DEFAULT '',
			state TEXT NOT NULL DEFAULT '',
			reason TEXT NOT NULL DEFAULT ''
		)",
    "CREATE INDEX IF NOT EXISTS idx_unit_handoffs_unit ON unit_handoffs(unit_id, seq)",
    "DO $$ BEGIN
			IF NOT EXISTS (
				SELECT 1 FROM information_schema.columns
				WHERE table_schema = current_schema() AND table_name = 'factories'
					AND column_name = 'project_id'
			) THEN
				ALTER TABLE factories ADD COLUMN project_id TEXT NOT NULL REFERENCES projects(id);
			END IF;
		END $$",
    "DO $$ BEGIN
			IF NOT EXISTS (
				SELECT 1 FROM information_schema.columns
				WHERE table_schema = current_schema() AND table_name = 'units_of_work'
					AND column_name = 'project_id'
			) THEN
				ALTER TABLE units_of_work ADD COLUMN project_id TEXT NOT NULL REFERENCES projects(id);
			END IF;
		END $$",
    "CREATE INDEX IF NOT EXISTS idx_factories_project ON factories(project_id)",
    "CREATE INDEX IF NOT EXISTS idx_units_of_work_project ON units_of_work(project_id)",
    "CREATE TABLE IF NOT EXISTS github_apps (
			id TEXT PRIMARY KEY,
			app_id BIGINT NOT NULL UNIQUE,
			slug TEXT NOT NULL,
			name TEXT NOT NULL,
			owner TEXT NOT NULL DEFAULT '',
			client_id TEXT NOT NULL,
			html_url TEXT NOT NULL,
			pem_sealed TEXT NOT NULL,
			client_secret_sealed TEXT NOT NULL,
			webhook_secret_sealed TEXT NOT NULL DEFAULT '',
			created_by TEXT NOT NULL,
			created_at TIMESTAMPTZ NOT NULL
		)",
    "CREATE TABLE IF NOT EXISTS github_connections (
			id TEXT PRIMARY KEY,
			github_id BIGINT NOT NULL UNIQUE,
			login TEXT NOT NULL,
			token_sealed TEXT NOT NULL,
			created_by TEXT NOT NULL,
			created_at TIMESTAMPTZ NOT NULL
		)",
    "CREATE TABLE IF NOT EXISTS workbench_sessions (
			id TEXT PRIMARY KEY,
			unit_id TEXT NOT NULL REFERENCES units_of_work(id),
			agent TEXT NOT NULL,
			state TEXT NOT NULL,
			step TEXT NOT NULL DEFAULT '',
			reason TEXT NOT NULL DEFAULT '',
			sandbox_id TEXT NOT NULL DEFAULT '',
			preview_port INTEGER,
			created_by TEXT NOT NULL,
			created_at TIMESTAMPTZ NOT NULL,
			updated_at TIMESTAMPTZ NOT NULL,
			ended_at TIMESTAMPTZ
		)",
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_workbench_sessions_active ON workbench_sessions(unit_id) WHERE state NOT IN ('failed', 'stopped')",
    "CREATE INDEX IF NOT EXISTS idx_workbench_sessions_unit ON workbench_sessions(unit_id, created_at)",
    "CREATE INDEX IF NOT EXISTS idx_workbench_sessions_sandbox ON workbench_sessions(id) WHERE sandbox_id <> ''",
    "CREATE TABLE IF NOT EXISTS sign_ins (
			token_hash TEXT PRIMARY KEY,
			user_id TEXT NOT NULL,
			created_at TIMESTAMPTZ NOT NULL,
			expires_at TIMESTAMPTZ NOT NULL
		)",
];

pub(crate) async fn run(pool: &PgPool) -> Result<()> {
    for statement in MIGRATIONS {
        apply_giving_way(pool, statement).await?;
    }
    Ok(())
}

async fn apply_giving_way(pool: &PgPool, statement: &'static str) -> Result<()> {
    let mut attempt = 1;
    loop {
        match apply(pool, statement).await {
            Err(Error::Migrate { context, source })
                if tries_again(attempt, sqlstate(&source).as_deref()) =>
            {
                tracing::info!(attempt, step = %context, "migration gave way to running queries");
                attempt += 1;
                tokio::time::sleep(PAUSE).await;
            }
            outcome => return outcome,
        }
    }
}

fn tries_again(attempt: u32, sqlstate: Option<&str>) -> bool {
    attempt < ATTEMPTS && matches!(sqlstate, Some(LOCK_NOT_AVAILABLE | DEADLOCK_DETECTED))
}

fn sqlstate(error: &sqlx::Error) -> Option<String> {
    error
        .as_database_error()
        .and_then(|database| database.code())
        .map(|code| code.into_owned())
}

fn migrate_err(context: &str) -> impl FnOnce(sqlx::Error) -> Error {
    let context = context.to_owned();
    move |source| Error::Migrate { context, source }
}

async fn apply(pool: &PgPool, statement: &'static str) -> Result<()> {
    let guarded = format!(
        "SELECT pg_advisory_xact_lock({MIGRATION_LOCK_KEY}); \
         SET LOCAL lock_timeout = '{LOCK_WAIT}'; \
         {statement}"
    );
    sqlx::raw_sql(trusted(&guarded))
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(migrate_err(statement))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::lock_not_available(1, Some("55P03"), true)]
    #[case::deadlock_detected(1, Some("40P01"), true)]
    #[case::last_attempt_but_one(ATTEMPTS - 1, Some("55P03"), true)]
    #[case::last_attempt(ATTEMPTS, Some("55P03"), false)]
    #[case::last_attempt_on_a_deadlock(ATTEMPTS, Some("40P01"), false)]
    #[case::unique_violation(1, Some("23505"), false)]
    #[case::syntax_error(1, Some("42601"), false)]
    #[case::not_a_database_error(1, None, false)]
    fn a_statement_is_tried_again_only_on_a_lock_conflict_and_a_bounded_number_of_times(
        #[case] attempt: u32,
        #[case] sqlstate: Option<&str>,
        #[case] expected: bool,
    ) {
        assert_eq!(tries_again(attempt, sqlstate), expected);
    }

    #[test]
    fn every_statement_is_idempotent() {
        for statement in MIGRATIONS {
            assert!(
                statement.contains("IF NOT EXISTS") || statement.contains("IF EXISTS"),
                "not idempotent: {statement}"
            );
        }
    }

    #[test]
    fn schema_has_every_go_table() {
        let tables = [
            "tasks",
            "sessions",
            "messages",
            "audit_log",
            "users",
            "automations",
            "apps",
            "providers",
            "agents",
            "brains",
            "brain_files",
            "brain_links",
            "brain_hashtags",
            "brain_graph",
            "dream_proposals",
            "task_tokens",
            "task_steps",
            "task_approvals",
            "projects",
            "factories",
            "factory_lines",
            "units_of_work",
            "unit_handoffs",
            "github_apps",
            "github_connections",
            "workbench_sessions",
            "sign_ins",
        ];
        for table in tables {
            let needle = format!("CREATE TABLE IF NOT EXISTS {table} (");
            assert_eq!(
                MIGRATIONS.iter().filter(|m| m.contains(&needle)).count(),
                1,
                "{table}"
            );
        }
    }

    #[test]
    fn appended_statements_never_touch_the_go_ones() {
        // The Go schema ends with the dream_proposals index; everything after
        // it is additive (specs 7.4.3.2, 7.4.4.1).
        let boundary = MIGRATIONS
            .iter()
            .position(|m| m.contains("idx_dream_proposals_brain"))
            .unwrap();
        for statement in &MIGRATIONS[boundary + 1..] {
            assert!(
                statement.starts_with("CREATE TABLE IF NOT EXISTS")
                    || statement.starts_with("CREATE INDEX IF NOT EXISTS")
                    || statement.starts_with("CREATE UNIQUE INDEX IF NOT EXISTS")
                    || statement.starts_with("ALTER TABLE tasks ADD COLUMN IF NOT EXISTS")
                    || statement.contains("ALTER TABLE factories ADD COLUMN project_id")
                    || statement.contains("ALTER TABLE units_of_work ADD COLUMN project_id"),
                "not additive: {statement}"
            );
        }
    }

    #[test]
    fn extension_comes_first() {
        assert_eq!(MIGRATIONS[0], "CREATE EXTENSION IF NOT EXISTS vector");
    }
}
