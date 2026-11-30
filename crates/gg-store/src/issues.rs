//! Quests: project issues, labels, milestones, comments, events and MR links.

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::json;
use sqlx::PgConnection;

use crate::{Result, Role, Store, StoreError, User, audit::audit_in, users::COLS};

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, serde::Serialize, serde::Deserialize)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum IssueState {
    Open,
    Closed,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Issue {
    pub id: i64,
    pub project_id: i64,
    pub number: i64,
    pub title: String,
    pub description: String,
    pub state: IssueState,
    pub author_id: i64,
    pub assignee_id: Option<i64>,
    pub milestone_id: Option<i64>,
    pub reviewer_share_permille: i32,
    pub closed_by_mr_id: Option<i64>,
    pub closed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// Escrow balance (computed).
    pub bounty: i64,
    /// An open merge request links this issue (computed).
    pub in_review: bool,
}

const ISSUE_COLS: &str = "i.id, i.project_id, i.number, i.title, i.description, i.state, i.author_id,
    i.assignee_id, i.milestone_id, i.reviewer_share_permille, i.closed_by_mr_id, i.closed_at,
    i.created_at, i.updated_at,
    COALESCE((SELECT a.balance FROM accounts a WHERE a.kind = 'escrow' AND a.owner_id = i.id), 0) AS bounty,
    EXISTS (SELECT 1 FROM mr_issue_links l JOIN merge_requests m ON m.id = l.mr_id
            WHERE l.issue_id = i.id AND m.state = 'open') AS in_review";

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct Label {
    pub id: i64,
    pub project_id: i64,
    pub name: String,
    pub color: String,
}

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize)]
pub struct Milestone {
    pub id: i64,
    pub project_id: i64,
    pub title: String,
    pub due_on: Option<NaiveDate>,
    pub state: String,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct IssueComment {
    pub id: i64,
    pub issue_id: i64,
    pub author_id: i64,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub edited_at: Option<DateTime<Utc>>,
    pub deleted: bool,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct IssueEvent {
    pub id: i64,
    pub issue_id: i64,
    pub actor_id: Option<i64>,
    pub kind: String,
    pub data: serde_json::Value,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default)]
pub struct IssueFilter {
    pub state: Option<IssueState>,
    pub label: Option<i64>,
    pub milestone: Option<i64>,
    /// `Some(None)` = unassigned.
    pub assignee: Option<Option<i64>>,
    pub q: Option<String>,
    pub limit: i64,
    pub offset: i64,
}

/// A linked merge request: `(repository name, number, title, state)`.
pub type LinkedMr = (String, i64, String, String);

pub async fn event_in(
    conn: &mut PgConnection,
    issue_id: i64,
    actor: Option<i64>,
    kind: &str,
    data: serde_json::Value,
) -> Result<()> {
    sqlx::query("INSERT INTO issue_events (issue_id, actor_id, kind, data) VALUES ($1,$2,$3,$4)")
        .bind(issue_id)
        .bind(actor)
        .bind(kind)
        .bind(data)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Locks the issue row and returns it.
pub async fn lock_issue(conn: &mut PgConnection, issue_id: i64) -> Result<Issue> {
    sqlx::query("SELECT 1 FROM issues WHERE id = $1 FOR UPDATE")
        .bind(issue_id)
        .execute(&mut *conn)
        .await?;
    issue_in(conn, issue_id)
        .await?
        .ok_or_else(|| StoreError::Invalid("unknown issue".into()))
}

pub async fn issue_in(conn: &mut PgConnection, issue_id: i64) -> Result<Option<Issue>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {ISSUE_COLS} FROM issues i WHERE i.id = $1"
    ))
    .bind(issue_id)
    .fetch_optional(&mut *conn)
    .await?)
}

impl Store {
    /// Opens issue `#next` in the project, snapshotting its reviewer share.
    pub async fn create_issue(
        &self,
        project_id: i64,
        author_id: i64,
        title: &str,
        description: &str,
    ) -> Result<Issue> {
        let mut tx = self.pool.begin().await?;
        let (number, share): (i64, i32) = sqlx::query_as(
            "UPDATE projects SET next_issue_number = next_issue_number + 1 WHERE id = $1
             RETURNING next_issue_number - 1, reviewer_share_permille",
        )
        .bind(project_id)
        .fetch_one(&mut *tx)
        .await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO issues (project_id, number, title, description, author_id, reviewer_share_permille)
             VALUES ($1,$2,$3,$4,$5,$6) RETURNING id",
        )
        .bind(project_id)
        .bind(number)
        .bind(title)
        .bind(description)
        .bind(author_id)
        .bind(share)
        .fetch_one(&mut *tx)
        .await?;
        event_in(&mut tx, id, Some(author_id), "opened", json!({})).await?;
        let issue = issue_in(&mut tx, id).await?.expect("just inserted");
        tx.commit().await?;
        Ok(issue)
    }

    pub async fn issue_by_number(&self, project_id: i64, number: i64) -> Result<Option<Issue>> {
        Ok(sqlx::query_as(&format!(
            "SELECT {ISSUE_COLS} FROM issues i WHERE i.project_id = $1 AND i.number = $2"
        ))
        .bind(project_id)
        .bind(number)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn issue_by_id(&self, id: i64) -> Result<Option<Issue>> {
        issue_in(&mut *self.pool.acquire().await?, id).await
    }

    pub async fn list_issues(&self, project_id: i64, f: &IssueFilter) -> Result<Vec<Issue>> {
        let (assignee_filter, assignee) = match f.assignee {
            None => (false, None),
            Some(a) => (true, a),
        };
        Ok(sqlx::query_as(&format!(
            "SELECT {ISSUE_COLS} FROM issues i
             WHERE i.project_id = $1
               AND ($2::TEXT IS NULL OR i.state = $2)
               AND ($3::BIGINT IS NULL OR EXISTS (SELECT 1 FROM issue_labels il WHERE il.issue_id = i.id AND il.label_id = $3))
               AND ($4::BIGINT IS NULL OR i.milestone_id = $4)
               AND (NOT $5 OR i.assignee_id IS NOT DISTINCT FROM $6)
               AND ($7::TEXT IS NULL OR i.title ILIKE '%' || $7 || '%')
             ORDER BY i.number DESC LIMIT $8 OFFSET $9"
        ))
        .bind(project_id)
        .bind(f.state.map(|s| match s {
            IssueState::Open => "open",
            IssueState::Closed => "closed",
        }))
        .bind(f.label)
        .bind(f.milestone)
        .bind(assignee_filter)
        .bind(assignee)
        .bind(f.q.as_deref().map(|q| {
            q.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        }))
        .bind(f.limit)
        .bind(f.offset)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn update_issue_text(&self, id: i64, title: &str, description: &str) -> Result<()> {
        sqlx::query(
            "UPDATE issues SET title = $2, description = $3, updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .bind(title)
        .bind(description)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Replaces the issue's labels; every label must belong to `project_id`.
    pub async fn set_issue_labels(
        &self,
        project_id: i64,
        issue_id: i64,
        labels: &[i64],
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let known: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM labels WHERE project_id = $1 AND id = ANY($2)",
        )
        .bind(project_id)
        .bind(labels)
        .fetch_one(&mut *tx)
        .await?;
        let mut uniq = labels.to_vec();
        uniq.sort();
        uniq.dedup();
        if known != uniq.len() as i64 {
            return Err(StoreError::Invalid("unknown label".into()));
        }
        sqlx::query("DELETE FROM issue_labels WHERE issue_id = $1")
            .bind(issue_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO issue_labels (issue_id, label_id) SELECT $1, unnest($2::BIGINT[])",
        )
        .bind(issue_id)
        .bind(&uniq)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE issues SET updated_at = now() WHERE id = $1")
            .bind(issue_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn set_issue_milestone(
        &self,
        project_id: i64,
        issue_id: i64,
        milestone: Option<i64>,
    ) -> Result<()> {
        if let Some(m) = milestone
            && self.milestone(project_id, m).await?.is_none()
        {
            return Err(StoreError::Invalid("unknown milestone".into()));
        }
        sqlx::query("UPDATE issues SET milestone_id = $2, updated_at = now() WHERE id = $1")
            .bind(issue_id)
            .bind(milestone)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Claims an open, unassigned quest (single assignee). `Conflict("claimed"|"closed")`.
    pub async fn claim_issue(&self, issue_id: i64, user_id: i64) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let issue = lock_issue(&mut tx, issue_id).await?;
        if issue.state != IssueState::Open {
            return Err(StoreError::Conflict("closed".into()));
        }
        if issue.assignee_id.is_some() {
            return Err(StoreError::Conflict("claimed".into()));
        }
        sqlx::query("UPDATE issues SET assignee_id = $2, updated_at = now() WHERE id = $1")
            .bind(issue_id)
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
        event_in(&mut tx, issue_id, Some(user_id), "claimed", json!({})).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Sets or clears the assignee. Clearing someone else's claim is audited.
    pub async fn set_assignee(
        &self,
        issue_id: i64,
        assignee: Option<i64>,
        actor_id: i64,
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let issue = lock_issue(&mut tx, issue_id).await?;
        if issue.assignee_id == assignee {
            return Ok(());
        }
        if assignee.is_some() && issue.state != IssueState::Open {
            return Err(StoreError::Conflict("closed".into()));
        }
        sqlx::query("UPDATE issues SET assignee_id = $2, updated_at = now() WHERE id = $1")
            .bind(issue_id)
            .bind(assignee)
            .execute(&mut *tx)
            .await?;
        match assignee {
            Some(a) => {
                event_in(
                    &mut tx,
                    issue_id,
                    Some(actor_id),
                    "assigned",
                    json!({ "user": a }),
                )
                .await?
            }
            None => {
                event_in(
                    &mut tx,
                    issue_id,
                    Some(actor_id),
                    "unclaimed",
                    json!({ "user": issue.assignee_id }),
                )
                .await?;
                if issue.assignee_id != Some(actor_id) {
                    audit_in(
                        &mut tx,
                        Some(actor_id),
                        "quest.unassign",
                        json!({ "issue": issue_id, "user": issue.assignee_id }),
                    )
                    .await?;
                }
            }
        }
        tx.commit().await?;
        Ok(())
    }

    /// Closes an open issue without resolving it. `false` if it was not open.
    pub async fn close_issue(&self, issue_id: i64, actor_id: i64) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        let issue = lock_issue(&mut tx, issue_id).await?;
        if issue.state != IssueState::Open {
            return Ok(false);
        }
        sqlx::query(
            "UPDATE issues SET state = 'closed', closed_at = now(), updated_at = now() WHERE id = $1",
        )
        .bind(issue_id)
        .execute(&mut *tx)
        .await?;
        event_in(&mut tx, issue_id, Some(actor_id), "closed", json!({})).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Reopens a closed issue (bounty starts at whatever escrow holds, normally 0).
    pub async fn reopen_issue(&self, issue_id: i64, actor_id: i64) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        let issue = lock_issue(&mut tx, issue_id).await?;
        if issue.state != IssueState::Closed {
            return Ok(false);
        }
        // A quest a merge resolved (and paid) reopens only when that merge is reverted.
        if issue.closed_by_mr_id.is_some() {
            return Err(StoreError::Conflict("resolved".into()));
        }
        sqlx::query(
            "UPDATE issues SET state = 'open', closed_at = NULL, closed_by_mr_id = NULL,
                updated_at = now() WHERE id = $1",
        )
        .bind(issue_id)
        .execute(&mut *tx)
        .await?;
        event_in(&mut tx, issue_id, Some(actor_id), "reopened", json!({})).await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn issue_labels(&self, issue_ids: &[i64]) -> Result<Vec<(i64, Label)>> {
        let rows: Vec<(i64, i64, i64, String, String)> = sqlx::query_as(
            "SELECT il.issue_id, l.id, l.project_id, l.name, l.color FROM issue_labels il
             JOIN labels l ON l.id = il.label_id WHERE il.issue_id = ANY($1) ORDER BY lower(l.name)",
        )
        .bind(issue_ids)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(i, id, project_id, name, color)| {
                (
                    i,
                    Label {
                        id,
                        project_id,
                        name,
                        color,
                    },
                )
            })
            .collect())
    }

    pub async fn issue_events(&self, issue_id: i64) -> Result<Vec<IssueEvent>> {
        Ok(
            sqlx::query_as("SELECT * FROM issue_events WHERE issue_id = $1 ORDER BY id")
                .bind(issue_id)
                .fetch_all(&self.pool)
                .await?,
        )
    }

    // Labels and milestones.

    pub async fn labels(&self, project_id: i64) -> Result<Vec<Label>> {
        Ok(
            sqlx::query_as("SELECT * FROM labels WHERE project_id = $1 ORDER BY lower(name)")
                .bind(project_id)
                .fetch_all(&self.pool)
                .await?,
        )
    }

    pub async fn label_by_name(&self, project_id: i64, name: &str) -> Result<Option<Label>> {
        Ok(
            sqlx::query_as(
                "SELECT * FROM labels WHERE project_id = $1 AND lower(name) = lower($2)",
            )
            .bind(project_id)
            .bind(name)
            .fetch_optional(&self.pool)
            .await?,
        )
    }

    pub async fn create_label(&self, project_id: i64, name: &str, color: &str) -> Result<Label> {
        Ok(sqlx::query_as(
            "INSERT INTO labels (project_id, name, color) VALUES ($1,$2,$3) RETURNING *",
        )
        .bind(project_id)
        .bind(name)
        .bind(color)
        .fetch_one(&self.pool)
        .await?)
    }

    /// `false` if the label is not in the project.
    pub async fn update_label(
        &self,
        project_id: i64,
        id: i64,
        name: &str,
        color: &str,
    ) -> Result<bool> {
        Ok(
            sqlx::query(
                "UPDATE labels SET name = $3, color = $4 WHERE project_id = $1 AND id = $2",
            )
            .bind(project_id)
            .bind(id)
            .bind(name)
            .bind(color)
            .execute(&self.pool)
            .await?
            .rows_affected()
                > 0,
        )
    }

    pub async fn delete_label(&self, project_id: i64, id: i64) -> Result<bool> {
        Ok(
            sqlx::query("DELETE FROM labels WHERE project_id = $1 AND id = $2")
                .bind(project_id)
                .bind(id)
                .execute(&self.pool)
                .await?
                .rows_affected()
                > 0,
        )
    }

    pub async fn milestones(&self, project_id: i64) -> Result<Vec<Milestone>> {
        Ok(sqlx::query_as(
            "SELECT id, project_id, title, due_on, state FROM milestones WHERE project_id = $1
             ORDER BY state DESC, due_on NULLS LAST, id",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn milestone(&self, project_id: i64, id: i64) -> Result<Option<Milestone>> {
        Ok(sqlx::query_as(
            "SELECT id, project_id, title, due_on, state FROM milestones WHERE project_id = $1 AND id = $2",
        )
        .bind(project_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn create_milestone(
        &self,
        project_id: i64,
        title: &str,
        due_on: Option<NaiveDate>,
    ) -> Result<Milestone> {
        Ok(sqlx::query_as(
            "INSERT INTO milestones (project_id, title, due_on) VALUES ($1,$2,$3)
             RETURNING id, project_id, title, due_on, state",
        )
        .bind(project_id)
        .bind(title)
        .bind(due_on)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn update_milestone(&self, m: &Milestone) -> Result<bool> {
        Ok(sqlx::query(
            "UPDATE milestones SET title = $3, due_on = $4, state = $5 WHERE project_id = $1 AND id = $2",
        )
        .bind(m.project_id)
        .bind(m.id)
        .bind(&m.title)
        .bind(m.due_on)
        .bind(&m.state)
        .execute(&self.pool)
        .await?
        .rows_affected()
            > 0)
    }

    // Comments.

    pub async fn add_issue_comment(
        &self,
        issue_id: i64,
        author_id: i64,
        body: &str,
    ) -> Result<IssueComment> {
        Ok(sqlx::query_as(
            "INSERT INTO issue_comments (issue_id, author_id, body) VALUES ($1,$2,$3) RETURNING *",
        )
        .bind(issue_id)
        .bind(author_id)
        .bind(body)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn issue_comments(&self, issue_id: i64) -> Result<Vec<IssueComment>> {
        Ok(
            sqlx::query_as("SELECT * FROM issue_comments WHERE issue_id = $1 ORDER BY id")
                .bind(issue_id)
                .fetch_all(&self.pool)
                .await?,
        )
    }

    pub async fn issue_comment(&self, issue_id: i64, id: i64) -> Result<Option<IssueComment>> {
        Ok(
            sqlx::query_as("SELECT * FROM issue_comments WHERE issue_id = $1 AND id = $2")
                .bind(issue_id)
                .bind(id)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn edit_issue_comment(&self, id: i64, body: &str) -> Result<()> {
        sqlx::query("UPDATE issue_comments SET body = $2, edited_at = now() WHERE id = $1")
            .bind(id)
            .bind(body)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_issue_comment(&self, id: i64) -> Result<()> {
        sqlx::query("UPDATE issue_comments SET deleted = true, body = '' WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // Merge request links (R1).

    /// Links the MR to the issues `numbers` of `project_id` (unknown numbers are ignored).
    pub async fn set_mr_links(&self, mr_id: i64, project_id: i64, numbers: &[i64]) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM mr_issue_links WHERE mr_id = $1")
            .bind(mr_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO mr_issue_links (mr_id, issue_id)
             SELECT $1, id FROM issues WHERE project_id = $2 AND number = ANY($3)",
        )
        .bind(mr_id)
        .bind(project_id)
        .bind(numbers)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn links_for_mr(&self, mr_id: i64) -> Result<Vec<Issue>> {
        Ok(sqlx::query_as(&format!(
            "SELECT {ISSUE_COLS} FROM issues i JOIN mr_issue_links l ON l.issue_id = i.id
             WHERE l.mr_id = $1 ORDER BY i.number"
        ))
        .bind(mr_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn mrs_for_issue(&self, issue_id: i64) -> Result<Vec<LinkedMr>> {
        Ok(sqlx::query_as(
            "SELECT r.name, m.number, m.title, m.state FROM mr_issue_links l
             JOIN merge_requests m ON m.id = l.mr_id JOIN repositories r ON r.id = m.repo_id
             WHERE l.issue_id = $1 ORDER BY m.created_at",
        )
        .bind(issue_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Every member of the project with their role.
    pub async fn members(&self, project_id: i64) -> Result<Vec<(User, Role)>> {
        let cols = COLS
            .split(", ")
            .map(|c| format!("u.{c}"))
            .collect::<Vec<_>>()
            .join(", ");
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT m.role FROM project_members m JOIN users u ON u.id = m.user_id
             WHERE m.project_id = $1 ORDER BY lower(u.username)",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?;
        let users: Vec<User> = sqlx::query_as(&format!(
            "SELECT {cols} FROM project_members m JOIN users u ON u.id = m.user_id
             WHERE m.project_id = $1 ORDER BY lower(u.username)"
        ))
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(users
            .into_iter()
            .zip(rows)
            .filter_map(|(u, (r,))| r.parse().ok().map(|r| (u, r)))
            .collect())
    }
}
