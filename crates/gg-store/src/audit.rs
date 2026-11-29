//! Audit events for admin, permission and economy actions (UI in milestone 7).

use sqlx::PgConnection;

use crate::{Result, Store};

pub async fn audit_in(
    conn: &mut PgConnection,
    actor: Option<i64>,
    action: &str,
    data: serde_json::Value,
) -> Result<()> {
    sqlx::query("INSERT INTO audit_events (actor_id, action, data) VALUES ($1,$2,$3)")
        .bind(actor)
        .bind(action)
        .bind(data)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

impl Store {
    pub async fn audit(
        &self,
        actor: Option<i64>,
        action: &str,
        data: serde_json::Value,
    ) -> Result<()> {
        audit_in(&mut *self.pool.acquire().await?, actor, action, data).await
    }
}
