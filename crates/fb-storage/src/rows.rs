use chrono::{DateTime, Utc};
use sqlx::{Row, postgres::PgRow};

use crate::error::{Error, Result};

pub(crate) fn text(row: &PgRow, column: &'static str, context: &'static str) -> Result<String> {
    Ok(row
        .try_get::<Option<String>, _>(column)
        .map_err(Error::query(context))?
        .unwrap_or_default())
}

pub(crate) fn get<'r, T>(row: &'r PgRow, column: &'static str, context: &'static str) -> Result<T>
where
    T: sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    row.try_get(column).map_err(Error::query(context))
}

pub(crate) fn opt_time(
    row: &PgRow,
    column: &'static str,
    context: &'static str,
) -> Result<Option<DateTime<Utc>>> {
    row.try_get(column).map_err(Error::query(context))
}

pub(crate) fn require(row: Option<PgRow>, what: &'static str) -> Result<PgRow> {
    row.ok_or(Error::NotFound(what))
}

pub(crate) fn trusted(sql: &str) -> sqlx::AssertSqlSafe<String> {
    sqlx::AssertSqlSafe(sql.to_owned())
}
