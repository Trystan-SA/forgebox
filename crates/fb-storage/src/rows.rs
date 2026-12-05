//! Small helpers for reading columns that may be NULL.

use chrono::{DateTime, Utc};
use sqlx::{Row, postgres::PgRow};

use crate::error::{Error, Result};

/// Reads a TEXT column; NULL becomes the empty string (Go `sql.NullString`).
pub(crate) fn text(row: &PgRow, column: &'static str, context: &'static str) -> Result<String> {
    Ok(row
        .try_get::<Option<String>, _>(column)
        .map_err(Error::query(context))?
        .unwrap_or_default())
}

/// Reads a non-null column.
pub(crate) fn get<'r, T>(row: &'r PgRow, column: &'static str, context: &'static str) -> Result<T>
where
    T: sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    row.try_get(column).map_err(Error::query(context))
}

/// Reads a nullable timestamp.
pub(crate) fn opt_time(
    row: &PgRow,
    column: &'static str,
    context: &'static str,
) -> Result<Option<DateTime<Utc>>> {
    row.try_get(column).map_err(Error::query(context))
}

/// Maps a missing row to [`Error::NotFound`].
pub(crate) fn require(row: Option<PgRow>, what: &'static str) -> Result<PgRow> {
    row.ok_or(Error::NotFound(what))
}

/// Marks SQL built only from this crate's column-list constants as safe for
/// sqlx's dynamic-SQL check. Never pass caller-supplied text.
pub(crate) fn trusted(sql: &str) -> sqlx::AssertSqlSafe<String> {
    sqlx::AssertSqlSafe(sql.to_owned())
}
