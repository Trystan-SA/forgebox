use async_trait::async_trait;
use sqlx::PgConnection;
use sqlx::postgres::PgRow;
use uuid::Uuid;

use crate::error::{Error, Result};
use crate::form::Attachment;
use crate::rows::{get, trusted};
use crate::store::PgStore;
use crate::unit_journal::{AttachmentInfo, Kind, Note, Record, UnitJournal, Usage, check_text};
use crate::work::{Move, Unit, UnitState};
use crate::work_pg::{JOURNAL_COLUMNS, UNIT_COLUMNS, insert_record, insert_unit};

fn record(row: &PgRow) -> Result<Record> {
    const C: &str = "scan journal record";
    Ok(Record {
        id: get(row, "id", C)?,
        unit_id: get(row, "unit_id", C)?,
        at: get(row, "at", C)?,
        kind: Kind::parse(&get::<String>(row, "kind", C)?)?,
        actor: get(row, "actor", C)?,
        factory_id: get(row, "factory_id", C)?,
        line_id: get(row, "line_id", C)?,
        node_id: get(row, "node_id", C)?,
        from_line_id: get(row, "from_line_id", C)?,
        from_state: UnitState::parse_stored(&get::<String>(row, "from_state", C)?)?,
        to_state: UnitState::parse_stored(&get::<String>(row, "to_state", C)?)?,
        text: get(row, "text", C)?,
        usage: None,
    })
}

fn usage(row: &PgRow) -> Result<Option<Usage>> {
    const C: &str = "scan journal usage";
    let Some(input_tokens) = get::<Option<i64>>(row, "input_tokens", C)? else {
        return Ok(None);
    };
    Ok(Some(Usage {
        input_tokens,
        cache_read_tokens: get(row, "cache_read_tokens", C)?,
        cache_write_tokens: get(row, "cache_write_tokens", C)?,
        output_tokens: get(row, "output_tokens", C)?,
    }))
}

#[async_trait]
impl UnitJournal for PgStore {
    async fn receive_request(
        &self,
        unit: &Unit,
        actor: &str,
        text: &str,
        attachments: &[Attachment],
    ) -> Result<()> {
        const C: &str = "receive request";
        let mut tx = self.pool.begin().await.map_err(Error::query(C))?;
        insert_unit(&mut tx, unit).await?;
        insert_record(&mut tx, &Record::about(unit, Kind::Received, actor, text)).await?;
        for attachment in attachments {
            sqlx::query(
                "INSERT INTO unit_attachments (id, unit_id, name, media_type, size, data, at)
                 VALUES ($1, $2, $3, $4, $5, $6, NOW())",
            )
            .bind(&attachment.id)
            .bind(&unit.id)
            .bind(&attachment.name)
            .bind(&attachment.media_type)
            .bind(i32::try_from(attachment.bytes.len()).unwrap_or(i32::MAX))
            .bind(&attachment.bytes)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        }
        tx.commit().await.map_err(Error::query(C))
    }

    async fn list_attachments(&self, unit_id: &str) -> Result<Vec<AttachmentInfo>> {
        const C: &str = "list attachments";
        let rows = sqlx::query(
            "SELECT id, unit_id, name, media_type, size, at FROM unit_attachments
             WHERE unit_id = $1 ORDER BY seq",
        )
        .bind(unit_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query(C))?;
        rows.iter()
            .map(|row| {
                Ok(AttachmentInfo {
                    id: get(row, "id", C)?,
                    unit_id: get(row, "unit_id", C)?,
                    name: get(row, "name", C)?,
                    media_type: get(row, "media_type", C)?,
                    size: i64::from(get::<i32>(row, "size", C)?),
                    at: get(row, "at", C)?,
                })
            })
            .collect()
    }

    async fn get_attachment(&self, unit_id: &str, id: &str) -> Result<Option<Attachment>> {
        const C: &str = "get attachment";
        let row = sqlx::query(
            "SELECT id, name, media_type, data FROM unit_attachments WHERE unit_id = $1 AND id = $2",
        )
        .bind(unit_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query(C))?;
        row.as_ref()
            .map(|row| {
                Ok(Attachment {
                    id: get(row, "id", C)?,
                    name: get(row, "name", C)?,
                    media_type: get(row, "media_type", C)?,
                    bytes: get(row, "data", C)?,
                })
            })
            .transpose()
    }

    async fn list_journal(&self, unit_id: &str) -> Result<Vec<Record>> {
        let sql = format!(
            "SELECT {JOURNAL_COLUMNS}, input_tokens, cache_read_tokens, cache_write_tokens,
                    output_tokens
             FROM unit_journal LEFT JOIN unit_journal_usage ON record_id = id
             WHERE unit_id = $1 ORDER BY seq"
        );
        let rows = sqlx::query(trusted(&sql))
            .bind(unit_id)
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("list journal"))?;
        rows.iter()
            .map(|row| {
                Ok(Record {
                    usage: usage(row)?,
                    ..record(row)?
                })
            })
            .collect()
    }

    async fn advance_unit(&self, id: &str, line_id: &str, actor: &str) -> Result<Move> {
        let mut conn = self
            .pool
            .acquire()
            .await
            .map_err(Error::query("advance unit of work"))?;
        let row = advance_on(&mut conn, id, line_id, actor).await?;
        self.settle(id, row).await
    }

    async fn transition_unit(
        &self,
        id: &str,
        actor: &str,
        next: UnitState,
        reason: &str,
    ) -> Result<Move> {
        let mut conn = self
            .pool
            .acquire()
            .await
            .map_err(Error::query("change state of unit of work"))?;
        let row = transition_on(&mut conn, id, actor, next, reason).await?;
        self.settle(id, row).await
    }

    async fn note_unit(
        &self,
        id: &str,
        actor: &str,
        note: Note,
        text: &str,
    ) -> Result<Option<Record>> {
        check_text(text).map_err(|err| Error::data("journal note", err.to_string()))?;
        let sql = format!(
            "INSERT INTO unit_journal ({JOURNAL_COLUMNS})
             SELECT $2, id, NOW(), $3, $4, COALESCE(factory_id, ''), COALESCE(line_id, ''),
                    node_id, '', '', state, $5
             FROM units_of_work
             WHERE id = $1 AND place = 'factory'
             RETURNING {JOURNAL_COLUMNS}"
        );
        let row = sqlx::query(trusted(&sql))
            .bind(id)
            .bind(Uuid::new_v4().to_string())
            .bind(note.kind().as_str())
            .bind(actor)
            .bind(text)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::query("write journal note"))?;
        row.as_ref().map(record).transpose()
    }

    async fn meter_record(&self, record_id: &str, usage: Usage) -> Result<()> {
        sqlx::query(
            "INSERT INTO unit_journal_usage
                 (record_id, input_tokens, cache_read_tokens, cache_write_tokens, output_tokens)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(record_id)
        .bind(usage.input_tokens)
        .bind(usage.cache_read_tokens)
        .bind(usage.cache_write_tokens)
        .bind(usage.output_tokens)
        .execute(&self.pool)
        .await
        .map(drop)
        .map_err(Error::query("write journal usage"))
    }
}

pub(crate) async fn advance_on(
    conn: &mut PgConnection,
    id: &str,
    line_id: &str,
    actor: &str,
) -> Result<Option<PgRow>> {
    let sql = format!(
        "WITH prev AS (
             SELECT id, COALESCE(line_id, '') AS was_line FROM units_of_work
             WHERE id = $1 AND place = 'factory' AND state = 'in_progress'
               AND COALESCE(line_id, '') <> $2
               AND EXISTS (SELECT 1 FROM factory_lines l
                           WHERE l.factory_id = units_of_work.factory_id
                             AND l.automation_id = $2)
             FOR UPDATE
         ), moved AS (
             UPDATE units_of_work
             SET line_id = $2, node_id = '', updated_at = NOW()
             WHERE id IN (SELECT id FROM prev)
             RETURNING {UNIT_COLUMNS}
         ), journal AS (
             INSERT INTO unit_journal ({JOURNAL_COLUMNS})
             SELECT $4, moved.id, NOW(), 'moved', $3, moved.factory_id, moved.line_id,
                    moved.node_id, prev.was_line, 'in_progress', 'in_progress', ''
             FROM moved JOIN prev ON prev.id = moved.id
         )
         SELECT {UNIT_COLUMNS} FROM moved"
    );
    sqlx::query(trusted(&sql))
        .bind(id)
        .bind(line_id)
        .bind(actor)
        .bind(Uuid::new_v4().to_string())
        .fetch_optional(conn)
        .await
        .map_err(Error::query("advance unit of work"))
}

pub(crate) async fn enter_exit_on(
    conn: &mut PgConnection,
    id: &str,
    exit_id: &str,
    actor: &str,
) -> Result<bool> {
    let sql = format!(
        "WITH moved AS (
             UPDATE units_of_work
             SET node_id = $2, updated_at = NOW()
             WHERE id = $1 AND place = 'factory' AND state = 'in_progress'
               AND EXISTS (SELECT 1 FROM factory_exits x
                           WHERE x.factory_id = units_of_work.factory_id AND x.id = $2)
             RETURNING {UNIT_COLUMNS}
         ), journal AS (
             INSERT INTO unit_journal ({JOURNAL_COLUMNS})
             SELECT $4, id, NOW(), 'moved', $3, factory_id, line_id, node_id, line_id,
                    'in_progress', 'in_progress', ''
             FROM moved
         )
         SELECT {UNIT_COLUMNS} FROM moved"
    );
    let moved = sqlx::query(trusted(&sql))
        .bind(id)
        .bind(exit_id)
        .bind(actor)
        .bind(Uuid::new_v4().to_string())
        .fetch_optional(conn)
        .await
        .map_err(Error::query("send unit of work to an exit"))?;
    Ok(moved.is_some())
}

pub(crate) async fn transition_on(
    conn: &mut PgConnection,
    id: &str,
    actor: &str,
    next: UnitState,
    reason: &str,
) -> Result<Option<PgRow>> {
    let sources: Vec<String> = UnitState::sources_of(next)
        .into_iter()
        .map(|state| state.as_str().to_owned())
        .collect();
    let sql = format!(
        "WITH prev AS (
             SELECT id, state AS was_state FROM units_of_work
             WHERE id = $1 AND place = 'factory' AND state = ANY($2)
             FOR UPDATE
         ), moved AS (
             UPDATE units_of_work
             SET state = $3, reason = $4, updated_at = NOW()
             WHERE id IN (SELECT id FROM prev)
             RETURNING {UNIT_COLUMNS}
         ), journal AS (
             INSERT INTO unit_journal ({JOURNAL_COLUMNS})
             SELECT $6, moved.id, NOW(), $7, $5, moved.factory_id, moved.line_id,
                    moved.node_id, '', prev.was_state, moved.state, $4
             FROM moved JOIN prev ON prev.id = moved.id
         )
         SELECT {UNIT_COLUMNS} FROM moved"
    );
    sqlx::query(trusted(&sql))
        .bind(id)
        .bind(&sources)
        .bind(next.as_str())
        .bind(reason)
        .bind(actor)
        .bind(Uuid::new_v4().to_string())
        .bind(Kind::of_transition(next).as_str())
        .fetch_optional(conn)
        .await
        .map_err(Error::query("change state of unit of work"))
}
