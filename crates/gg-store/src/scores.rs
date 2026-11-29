use crate::{Result, ScoreRow, Store};

const COLS: &str = "id, mr_id, base_oid, head_oid, scorer_version, status, report, total_milli, \
    is_final, error, created_at";

impl Store {
    /// The preview row for `(mr, base, head, version)`, created as `pending` if missing.
    /// Returns whether it was created by this call.
    pub async fn upsert_pending_score(
        &self,
        mr_id: i64,
        base_oid: &str,
        head_oid: &str,
        version: i32,
    ) -> Result<(ScoreRow, bool)> {
        let created = sqlx::query_as::<_, ScoreRow>(&format!(
            "INSERT INTO mr_scores (mr_id, base_oid, head_oid, scorer_version, status)
             VALUES ($1,$2,$3,$4,'pending') ON CONFLICT DO NOTHING RETURNING {COLS}"
        ))
        .bind(mr_id)
        .bind(base_oid)
        .bind(head_oid)
        .bind(version)
        .fetch_optional(&self.pool)
        .await?;
        if let Some(row) = created {
            return Ok((row, true));
        }
        let row = self
            .score_for(mr_id, base_oid, head_oid, version)
            .await?
            .ok_or_else(|| crate::StoreError::Invalid("score row vanished".into()))?;
        Ok((row, false))
    }

    /// Completes (or resets to `pending`) a preview row; final rows are never touched.
    pub async fn finish_score(
        &self,
        id: i64,
        status: &str,
        report: Option<serde_json::Value>,
        total_milli: Option<i64>,
        error: Option<&str>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE mr_scores SET status = $2, report = $3, total_milli = $4, error = $5
             WHERE id = $1 AND NOT is_final",
        )
        .bind(id)
        .bind(status)
        .bind(report)
        .bind(total_milli)
        .bind(error)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The preview row for exactly these revisions and scorer version.
    pub async fn score_for(
        &self,
        mr_id: i64,
        base_oid: &str,
        head_oid: &str,
        version: i32,
    ) -> Result<Option<ScoreRow>> {
        Ok(sqlx::query_as::<_, ScoreRow>(&format!(
            "SELECT {COLS} FROM mr_scores WHERE mr_id = $1 AND base_oid = $2 AND head_oid = $3
             AND scorer_version = $4 AND NOT is_final"
        ))
        .bind(mr_id)
        .bind(base_oid)
        .bind(head_oid)
        .bind(version)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Most recently created preview row.
    pub async fn latest_score(&self, mr_id: i64) -> Result<Option<ScoreRow>> {
        Ok(sqlx::query_as::<_, ScoreRow>(&format!(
            "SELECT {COLS} FROM mr_scores WHERE mr_id = $1 AND NOT is_final ORDER BY id DESC LIMIT 1"
        ))
        .bind(mr_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn final_score(&self, mr_id: i64) -> Result<Option<ScoreRow>> {
        Ok(sqlx::query_as::<_, ScoreRow>(&format!(
            "SELECT {COLS} FROM mr_scores WHERE mr_id = $1 AND is_final"
        ))
        .bind(mr_id)
        .fetch_optional(&self.pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use crate::merge_requests::tests::{mr, setup};
    use crate::*;
    use sqlx::PgPool;

    #[sqlx::test]
    async fn pending_score_is_created_once(pool: PgPool) {
        let store = Store::from_pool(pool);
        let (u, r) = setup(&store).await;
        let m = mr(&store, &r, &u, "f").await;
        let (row, created) = store
            .upsert_pending_score(m.id, "bb", "aa", 1)
            .await
            .unwrap();
        assert!(created);
        assert_eq!(row.status, "pending");
        let (again, created) = store
            .upsert_pending_score(m.id, "bb", "aa", 1)
            .await
            .unwrap();
        assert!(!created);
        assert_eq!(again.id, row.id);
        store
            .finish_score(
                row.id,
                "ready",
                Some(serde_json::json!({"x": 1})),
                Some(1234),
                None,
            )
            .await
            .unwrap();
        let got = store.score_for(m.id, "bb", "aa", 1).await.unwrap().unwrap();
        assert_eq!(
            (got.status.as_str(), got.total_milli),
            ("ready", Some(1234))
        );
        assert_eq!(store.latest_score(m.id).await.unwrap().unwrap().id, row.id);
        assert!(
            store
                .score_for(m.id, "bb", "zz", 1)
                .await
                .unwrap()
                .is_none()
        );
    }
}
