pub mod queries;
pub mod seed_data;
pub mod seeder;
pub mod vocab;

use std::str::FromStr;
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::PgPool;

const INIT_MIGRATION_SQL: &str = include_str!("../../migrations/001_init.sql");

/// Connects to Supabase PostgreSQL (`DATABASE_URL`) with Supavisor/PgBouncer-safe
/// `statement_cache_capacity(0)` and idempotently applies `migrations/001_init.sql`.
pub async fn connect_and_migrate(database_url: &str) -> Result<PgPool, String> {
    let opts = PgConnectOptions::from_str(database_url.trim())
        .map_err(|e| format!("DATABASE_URL không hợp lệ: {e}"))?
        .statement_cache_capacity(0);

    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(20))
        .connect_with(opts)
        .await
        .map_err(|e| format!("Không thể kết nối Supabase PostgreSQL: {e}"))?;

    sqlx::raw_sql(INIT_MIGRATION_SQL)
        .execute(&pool)
        .await
        .map_err(|e| format!("Lỗi chạy migration PostgreSQL: {e}"))?;

    tracing::info!("Đã kết nối Supabase PostgreSQL và kiểm tra schema (14 bảng) thành công.");
    Ok(pool)
}
