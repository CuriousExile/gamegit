use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};

use crate::{FinalScore, MergeRequest, MrState, Result, ShapeKind, Store};

/// Everything a merge writes (see [`Store::merge_mr_tx`]).
pub struct MergeRecord<'a> {
    pub mr_id: i64,
    pub merged_by: Option<i64>,
    pub method: &'a str,
    pub merge_commit_oid: Option<&'a str>,
    pub score: Option<FinalScore>,
    pub history: &'a [(String, i64)],
    pub shapes: &'a [([u8; 16], ShapeKind)],
    /// `None` for merges made outside Gamegit (R3).
    pub rewards: Option<Rewards>,
}

/// Who is rewarded for a merge made through Gamegit.
#[derive(Debug, Clone, Default)]
pub struct Rewards {
    /// Users with a valid approval at merge time, excluding the author (sorted).
    pub reviewers: Vec<i64>,
    /// `false` for merge requests that revert earlier ones (R6).
    pub award_xp: bool,
    /// Merge requests this merge reverts (R4).
    pub reverts: Vec<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct MergeSettlement {
    pub merged: bool,
    /// `(user, xp milli)` granted.
    pub xp: Vec<(i64, i64)>,
    pub payouts: Vec<Payout>,
    /// Merge requests reversed by this merge.
    pub reversed: Vec<i64>,
}

#[derive(Debug, Clone)]
pub struct Payout {
    pub issue_number: i64,
    /// `(user, gold)`, developer first.
    pub legs: Vec<(i64, i64)>,
}

const COLS: &str = "id, repo_id, number, title, description, author_id, source_branch, \
    target_branch, head_oid, base_oid, state, merge_method, merged_by, merged_at, \
    merge_commit_oid, created_at, updated_at, closed_at";

impl Store {
    /// Creates an open merge request with the repository's next number.
    #[allow(clippy::too_many_arguments)]
    pub async fn create_mr(
        &self,
        repo_id: i64,
        author_id: i64,
        title: &str,
        description: &str,
        source: &str,
        target: &str,
        head_oid: &str,
        base_oid: Option<&str>,
    ) -> Result<MergeRequest> {
        let mut tx = self.pool.begin().await?;
        let (number,): (i64,) = sqlx::query_as(
            "UPDATE repositories SET next_mr_number = next_mr_number + 1 WHERE id = $1
             RETURNING next_mr_number - 1",
        )
        .bind(repo_id)
        .fetch_one(&mut *tx)
        .await?;
        let mr = sqlx::query_as::<_, MergeRequest>(&format!(
            "INSERT INTO merge_requests (repo_id, number, title, description, author_id,
                source_branch, target_branch, head_oid, base_oid)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING {COLS}"
        ))
        .bind(repo_id)
        .bind(number)
        .bind(title)
        .bind(description)
        .bind(author_id)
        .bind(source)
        .bind(target)
        .bind(head_oid)
        .bind(base_oid)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(mr)
    }

    pub async fn mr_by_number(&self, repo_id: i64, number: i64) -> Result<Option<MergeRequest>> {
        Ok(sqlx::query_as::<_, MergeRequest>(&format!(
            "SELECT {COLS} FROM merge_requests WHERE repo_id = $1 AND number = $2"
        ))
        .bind(repo_id)
        .bind(number)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn mr_by_id(&self, id: i64) -> Result<Option<MergeRequest>> {
        Ok(sqlx::query_as::<_, MergeRequest>(&format!(
            "SELECT {COLS} FROM merge_requests WHERE id = $1"
        ))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Newest first.
    pub async fn list_mrs(
        &self,
        repo_id: i64,
        state: Option<MrState>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<MergeRequest>> {
        Ok(sqlx::query_as::<_, MergeRequest>(&format!(
            "SELECT {COLS} FROM merge_requests
             WHERE repo_id = $1 AND ($2::TEXT IS NULL OR state = $2)
             ORDER BY number DESC LIMIT $3 OFFSET $4"
        ))
        .bind(repo_id)
        .bind(state.map(|s| s.as_str()))
        .bind(limit)
        .bind(offset)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Open merge requests whose source or target is `branch`.
    pub async fn open_mrs_for_branch(
        &self,
        repo_id: i64,
        branch: &str,
    ) -> Result<Vec<MergeRequest>> {
        Ok(sqlx::query_as::<_, MergeRequest>(&format!(
            "SELECT {COLS} FROM merge_requests WHERE repo_id = $1 AND state = 'open'
             AND (source_branch = $2 OR target_branch = $2) ORDER BY number"
        ))
        .bind(repo_id)
        .bind(branch)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn open_mrs(&self, repo_id: i64) -> Result<Vec<MergeRequest>> {
        Ok(sqlx::query_as::<_, MergeRequest>(&format!(
            "SELECT {COLS} FROM merge_requests WHERE repo_id = $1 AND state = 'open' ORDER BY number"
        ))
        .bind(repo_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn update_mr_text(&self, id: i64, title: &str, description: &str) -> Result<()> {
        sqlx::query(
            "UPDATE merge_requests SET title = $2, description = $3, updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .bind(title)
        .bind(description)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Moves `from → to` if the merge request is still in `from`.
    pub async fn set_mr_state(&self, id: i64, from: MrState, to: MrState) -> Result<bool> {
        let r = sqlx::query(
            "UPDATE merge_requests SET state = $3, updated_at = now(),
                closed_at = CASE WHEN $3 = 'closed' THEN now() ELSE NULL END
             WHERE id = $1 AND state = $2",
        )
        .bind(id)
        .bind(from.as_str())
        .bind(to.as_str())
        .execute(&self.pool)
        .await?;
        Ok(r.rows_affected() == 1)
    }

    pub async fn set_mr_refs(&self, id: i64, head_oid: &str, base_oid: Option<&str>) -> Result<()> {
        sqlx::query(
            "UPDATE merge_requests SET head_oid = $2, base_oid = $3, updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .bind(head_oid)
        .bind(base_oid)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Settles a merge in one transaction (spec 6, R2-R7): marks the open merge request
    /// merged; stores its final score, score history and shape events; and, for merges made
    /// through Gamegit (`rewards` set), pays the quests it resolves and grants XP.
    /// `merged: false` (nothing written) if it was not open.
    pub async fn merge_mr_tx(&self, rec: MergeRecord<'_>) -> Result<MergeSettlement> {
        let mut tx = self.pool.begin().await?;
        let row: Option<(i64, i64, DateTime<Utc>)> = sqlx::query_as(
            "UPDATE merge_requests SET state = 'merged', merge_method = $3, merged_by = $2,
                merged_at = now(), merge_commit_oid = $4, updated_at = now()
             WHERE id = $1 AND state = 'open' RETURNING repo_id, author_id, merged_at",
        )
        .bind(rec.mr_id)
        .bind(rec.merged_by)
        .bind(rec.method)
        .bind(rec.merge_commit_oid)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((repo_id, author_id, at)) = row else {
            return Ok(MergeSettlement::default());
        };
        let mr_id = rec.mr_id;
        let total = rec.score.as_ref().map(|s| s.total_milli);
        if let Some(s) = rec.score {
            sqlx::query(
                "INSERT INTO mr_scores (mr_id, base_oid, head_oid, scorer_version, status, report,
                    total_milli, is_final) VALUES ($1,$2,$3,$4,$7,$5,$6,true)",
            )
            .bind(mr_id)
            .bind(&s.base_oid)
            .bind(&s.head_oid)
            .bind(s.scorer_version)
            .bind(&s.report)
            .bind(s.total_milli)
            .bind(&s.status)
            .execute(&mut *tx)
            .await?;
            for (key, raw) in rec.history {
                sqlx::query(
                    "INSERT INTO score_history (repo_id, author_id, mr_id, group_key, raw_milli, merged_at)
                     VALUES ($1,$2,$3,$4,$5,$6)",
                )
                .bind(repo_id)
                .bind(author_id)
                .bind(mr_id)
                .bind(key)
                .bind(raw)
                .bind(at)
                .execute(&mut *tx)
                .await?;
            }
            for (shape, kind) in rec.shapes {
                sqlx::query(
                    "INSERT INTO shape_events (repo_id, mr_id, shape, kind, at) VALUES ($1,$2,$3,$4,$5)",
                )
                .bind(repo_id)
                .bind(mr_id)
                .bind(&shape[..])
                .bind(kind.as_str())
                .bind(at)
                .execute(&mut *tx)
                .await?;
            }
        }
        let mut out = MergeSettlement {
            merged: true,
            ..Default::default()
        };
        if let Some(r) = rec.rewards {
            // Lock order (R10): every issue this merge touches (the quests it resolves and those
            // reopened by its reversals), in id order, before any account.
            sqlx::query(
                "SELECT id FROM issues WHERE id IN (SELECT issue_id FROM mr_issue_links WHERE mr_id = $1)
                    OR closed_by_mr_id = ANY($2) ORDER BY id FOR UPDATE",
            )
            .bind(mr_id)
            .bind(&r.reverts)
            .execute(&mut *tx)
            .await?;
            out.payouts =
                crate::bounties::pay_quests_in(&mut tx, mr_id, author_id, &r.reviewers).await?;
            if r.award_xp
                && let Some(total) = total.filter(|t| *t > 0)
            {
                let mut grants = vec![(author_id, "author", total)];
                for &rv in &r.reviewers {
                    grants.push((rv, "review", total / 10));
                }
                for (user, kind, amount) in grants {
                    if amount > 0 {
                        crate::xp::grant_xp_in(&mut tx, user, repo_id, mr_id, kind, amount, at)
                            .await?;
                        out.xp.push((user, amount));
                    }
                }
            }
            for &original in &r.reverts {
                if crate::reversals::reverse_mr_in(&mut tx, original, Some(mr_id), None).await? {
                    out.reversed.push(original);
                }
            }
        }
        tx.commit().await?;
        Ok(out)
    }

    /// Raw milli-points per group key the author earned in this repository since `since`.
    pub async fn history_for(
        &self,
        repo_id: i64,
        author_id: i64,
        since: DateTime<Utc>,
    ) -> Result<BTreeMap<String, u64>> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT group_key, sum(raw_milli)::BIGINT FROM score_history
             WHERE repo_id = $1 AND author_id = $2 AND merged_at >= $3 GROUP BY group_key",
        )
        .bind(repo_id)
        .bind(author_id)
        .bind(since)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(k, v)| (k, v.max(0) as u64))
            .collect())
    }

    /// Unit shapes added and removed by merges in this repository since `since`.
    pub async fn shape_events_since(
        &self,
        repo_id: i64,
        since: DateTime<Utc>,
    ) -> Result<(BTreeSet<[u8; 16]>, BTreeSet<[u8; 16]>)> {
        let rows: Vec<(Vec<u8>, String)> =
            sqlx::query_as("SELECT shape, kind FROM shape_events WHERE repo_id = $1 AND at >= $2")
                .bind(repo_id)
                .bind(since)
                .fetch_all(&self.pool)
                .await?;
        let (mut added, mut removed) = (BTreeSet::new(), BTreeSet::new());
        for (shape, kind) in rows {
            let Ok(s) = <[u8; 16]>::try_from(shape.as_slice()) else {
                continue;
            };
            if kind == "added" {
                added.insert(s);
            } else {
                removed.insert(s);
            }
        }
        Ok((added, removed))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::*;
    use sqlx::PgPool;

    pub async fn setup(store: &Store) -> (User, Repository) {
        let u = testutil::user(store, "alice").await;
        let p = store
            .create_project("guild", "Guild", "", u.id)
            .await
            .unwrap();
        let r = store.create_repo(p.id, "castle").await.unwrap();
        (u, r)
    }

    pub async fn mr(store: &Store, r: &Repository, u: &User, src: &str) -> MergeRequest {
        store
            .create_mr(r.id, u.id, "Title", "Body", src, "main", "aa", Some("bb"))
            .await
            .unwrap()
    }

    #[sqlx::test]
    async fn mr_numbers_are_per_repo_and_sequential(pool: PgPool) {
        let store = Store::from_pool(pool);
        let (u, r1) = setup(&store).await;
        let p = store.project_by_slug("guild").await.unwrap().unwrap();
        let r2 = store.create_repo(p.id, "keep").await.unwrap();
        for (i, src) in ["a", "b", "c"].iter().enumerate() {
            assert_eq!(mr(&store, &r1, &u, src).await.number, i as i64 + 1);
            assert_eq!(mr(&store, &r2, &u, src).await.number, i as i64 + 1);
        }
        let m = store.mr_by_number(r1.id, 2).await.unwrap().unwrap();
        assert_eq!(m.source_branch, "b");
        assert_eq!(m.state, MrState::Open);
        assert_eq!(m.base_oid.as_deref(), Some("bb"));
        let listed = store
            .list_mrs(r1.id, Some(MrState::Open), 10, 0)
            .await
            .unwrap();
        assert_eq!(
            listed.iter().map(|m| m.number).collect::<Vec<_>>(),
            [3, 2, 1]
        );
        assert_eq!(
            store.list_mrs(r1.id, None, 1, 1).await.unwrap()[0].number,
            2
        );
        assert!(store.mr_by_number(r1.id, 9).await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn one_open_mr_per_branch_pair(pool: PgPool) {
        let store = Store::from_pool(pool);
        let (u, r) = setup(&store).await;
        let first = mr(&store, &r, &u, "feature").await;
        let dup = store
            .create_mr(r.id, u.id, "T", "", "feature", "main", "aa", None)
            .await;
        assert!(matches!(dup, Err(StoreError::Conflict(_))), "{dup:?}");
        assert!(
            store
                .set_mr_state(first.id, MrState::Open, MrState::Closed)
                .await
                .unwrap()
        );
        let again = mr(&store, &r, &u, "feature").await;
        // The failed insert must not burn a number.
        assert_eq!(again.number, 2);
        assert_eq!(
            store
                .open_mrs_for_branch(r.id, "feature")
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store.open_mrs_for_branch(r.id, "main").await.unwrap().len(),
            1
        );
        assert!(
            store
                .open_mrs_for_branch(r.id, "other")
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[sqlx::test]
    async fn state_transition_is_guarded(pool: PgPool) {
        let store = Store::from_pool(pool);
        let (u, r) = setup(&store).await;
        let m = mr(&store, &r, &u, "f").await;
        assert!(
            !store
                .set_mr_state(m.id, MrState::Closed, MrState::Open)
                .await
                .unwrap()
        );
        assert!(
            store
                .set_mr_state(m.id, MrState::Open, MrState::Closed)
                .await
                .unwrap()
        );
        let closed = store.mr_by_number(r.id, 1).await.unwrap().unwrap();
        assert_eq!(closed.state, MrState::Closed);
        assert!(closed.closed_at.is_some());
        assert!(
            store
                .set_mr_state(m.id, MrState::Closed, MrState::Open)
                .await
                .unwrap()
        );
        let reopened = store.mr_by_number(r.id, 1).await.unwrap().unwrap();
        assert!(reopened.closed_at.is_none());
        store.update_mr_text(m.id, "New", "Desc").await.unwrap();
        store.set_mr_refs(m.id, "cc", Some("dd")).await.unwrap();
        let m2 = store.mr_by_number(r.id, 1).await.unwrap().unwrap();
        assert_eq!((m2.title.as_str(), m2.head_oid.as_str()), ("New", "cc"));
    }

    #[sqlx::test]
    async fn merge_tx_is_once_only(pool: PgPool) {
        let store = Store::from_pool(pool.clone());
        let (u, r) = setup(&store).await;
        let m = mr(&store, &r, &u, "f").await;
        let fin = FinalScore {
            status: "ready".into(),
            base_oid: "bb".into(),
            head_oid: "aa".into(),
            scorer_version: 1,
            report: serde_json::json!({"total_milli": 5000}),
            total_milli: 5000,
        };
        let history = vec![("src/a.rs".to_string(), 4000_i64)];
        let shapes = vec![([7u8; 16], ShapeKind::Added)];
        let merge = |fin: FinalScore| {
            let (store, history, shapes) = (store.clone(), history.clone(), shapes.clone());
            async move {
                store
                    .merge_mr_tx(crate::MergeRecord {
                        mr_id: m.id,
                        merged_by: Some(u.id),
                        method: "squash",
                        merge_commit_oid: Some("ee"),
                        score: Some(fin),
                        history: &history,
                        shapes: &shapes,
                        rewards: None,
                    })
                    .await
                    .unwrap()
            }
        };
        assert!(merge(fin.clone()).await.merged);
        assert!(!merge(fin).await.merged);
        let done = store.mr_by_number(r.id, 1).await.unwrap().unwrap();
        assert_eq!(done.state, MrState::Merged);
        assert_eq!(done.merge_method.as_deref(), Some("squash"));
        assert_eq!(done.merge_commit_oid.as_deref(), Some("ee"));
        let counts: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM mr_scores WHERE is_final),
                    (SELECT count(*) FROM score_history), (SELECT count(*) FROM shape_events)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(counts, (1, 1, 1));
        let f = store.final_score(m.id).await.unwrap().unwrap();
        assert_eq!(f.total_milli, Some(5000));
        // Final scores cannot be edited, not even directly in SQL.
        assert!(
            sqlx::query("UPDATE mr_scores SET total_milli = 1 WHERE is_final")
                .execute(&pool)
                .await
                .is_err()
        );
        assert!(
            sqlx::query("DELETE FROM mr_scores")
                .execute(&pool)
                .await
                .is_err()
        );
        // Removing the repository still cascades.
        store.delete_repo(r.id).await.unwrap();
    }

    #[sqlx::test]
    async fn merge_by_push_has_no_score(pool: PgPool) {
        let store = Store::from_pool(pool);
        let (u, r) = setup(&store).await;
        let m = mr(&store, &r, &u, "f").await;
        assert!(
            store
                .merge_mr_tx(crate::MergeRecord {
                    mr_id: m.id,
                    merged_by: Some(u.id),
                    method: "push",
                    merge_commit_oid: None,
                    score: None,
                    history: &[],
                    shapes: &[],
                    rewards: None,
                })
                .await
                .unwrap()
                .merged
        );
        assert!(store.final_score(m.id).await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn history_sums_within_window(pool: PgPool) {
        let store = Store::from_pool(pool.clone());
        let (u, r) = setup(&store).await;
        let bob = testutil::user(&store, "bob").await;
        for (src, who) in [("a", &u), ("b", &u), ("c", &bob)] {
            let m = mr(&store, &r, who, src).await;
            store
                .merge_mr_tx(crate::MergeRecord {
                    mr_id: m.id,
                    merged_by: Some(who.id),
                    method: "merge",
                    merge_commit_oid: Some("ee"),
                    score: Some(FinalScore {
                        status: "ready".into(),
                        base_oid: "bb".into(),
                        head_oid: "aa".into(),
                        scorer_version: 1,
                        report: serde_json::json!({}),
                        total_milli: 0,
                    }),
                    history: &[("k".into(), 1000), ("j".into(), 10)],
                    shapes: &[
                        ([1u8; 16], ShapeKind::Added),
                        ([2u8; 16], ShapeKind::Removed),
                    ],
                    rewards: None,
                })
                .await
                .unwrap();
        }
        sqlx::query("UPDATE score_history SET merged_at = now() - interval '20 days' WHERE mr_id = (SELECT id FROM merge_requests WHERE source_branch = 'a')")
            .execute(&pool)
            .await
            .unwrap();
        let since = chrono::Utc::now() - chrono::Duration::days(14);
        let h = store.history_for(r.id, u.id, since).await.unwrap();
        assert_eq!(h.get("k"), Some(&1000));
        assert_eq!(h.get("j"), Some(&10));
        let (added, removed) = store.shape_events_since(r.id, since).await.unwrap();
        assert!(added.contains(&[1u8; 16]) && removed.contains(&[2u8; 16]));
        assert_eq!(added.len(), 1);
    }
}
