//! Profiles, avatars and search (M6).

use chrono::{DateTime, Utc};

use crate::{Project, Repository, Result, Store, User};

/// A stored avatar.
pub struct Avatar {
    pub content_type: String,
    pub bytes: Vec<u8>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct QuestHit {
    pub project: String,
    pub number: i64,
    pub title: String,
    pub state: String,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct MrHit {
    pub owner: String,
    pub repo: String,
    pub number: i64,
    pub title: String,
    pub state: String,
}

/// `%q%` for ILIKE with the wildcards in `q` taken literally.
fn like(q: &str) -> String {
    let mut s = String::from("%");
    for c in q.chars() {
        if matches!(c, '%' | '_' | '\\') {
            s.push('\\');
        }
        s.push(c);
    }
    s.push('%');
    s
}

impl Store {
    /// Sets display name and bio; the personal namespace's name follows the display name.
    pub async fn update_profile(
        &self,
        user_id: i64,
        display_name: &str,
        bio: &str,
    ) -> Result<User> {
        let mut tx = self.pool.begin().await?;
        let u = sqlx::query_as::<_, User>(&format!(
            "UPDATE users SET display_name = $2, bio = $3 WHERE id = $1 RETURNING {}",
            crate::users::COLS
        ))
        .bind(user_id)
        .bind(display_name)
        .bind(bio)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query("UPDATE projects SET name = $2 WHERE owner_user_id = $1")
            .bind(user_id)
            .bind(display_name)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(u)
    }

    pub async fn set_avatar(&self, user_id: i64, content_type: &str, bytes: &[u8]) -> Result<()> {
        sqlx::query(
            "INSERT INTO avatars (user_id, content_type, bytes) VALUES ($1, $2, $3)
             ON CONFLICT (user_id) DO UPDATE SET content_type = $2, bytes = $3, updated_at = now()",
        )
        .bind(user_id)
        .bind(content_type)
        .bind(bytes)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_avatar(&self, user_id: i64) -> Result<()> {
        sqlx::query("DELETE FROM avatars WHERE user_id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn avatar(&self, user_id: i64) -> Result<Option<Avatar>> {
        let row: Option<(String, Vec<u8>, DateTime<Utc>)> = sqlx::query_as(
            "SELECT content_type, bytes, updated_at FROM avatars WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(content_type, bytes, updated_at)| Avatar {
            content_type,
            bytes,
            updated_at,
        }))
    }

    /// Usernames with an avatar and when it last changed.
    pub async fn avatar_versions(&self) -> Result<Vec<(String, DateTime<Utc>)>> {
        Ok(sqlx::query_as(
            "SELECT u.username, a.updated_at FROM avatars a JOIN users u ON u.id = a.user_id
             ORDER BY lower(u.username)",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn search_users(&self, q: &str, limit: i64) -> Result<Vec<User>> {
        Ok(sqlx::query_as::<_, User>(&format!(
            "SELECT {} FROM users WHERE username ILIKE $1 OR display_name ILIKE $1
             ORDER BY lower(username) LIMIT $2",
            crate::users::COLS
        ))
        .bind(like(q))
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn search_teams(&self, q: &str, limit: i64) -> Result<Vec<Project>> {
        Ok(sqlx::query_as::<_, Project>(&format!(
            "SELECT {} FROM projects p WHERE p.kind = 'team' AND (p.slug ILIKE $1 OR p.name ILIKE $1)
             ORDER BY p.slug LIMIT $2",
            crate::projects::COLS
        ))
        .bind(like(q))
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Readable repositories whose name or description matches.
    pub async fn search_repos(
        &self,
        viewer: i64,
        viewer_admin: bool,
        q: &str,
        limit: usize,
    ) -> Result<Vec<(Project, Repository)>> {
        let needle = q.to_lowercase();
        Ok(self
            .readable_repos(viewer, viewer_admin, None)
            .await?
            .into_iter()
            .filter(|(p, r)| {
                r.name.to_lowercase().contains(&needle)
                    || r.description.to_lowercase().contains(&needle)
                    || format!("{}/{}", p.slug, r.name).contains(&needle)
            })
            .take(limit)
            .collect())
    }

    /// Quests in projects the viewer belongs to (or all, for admins).
    pub async fn search_quests(
        &self,
        viewer: i64,
        viewer_admin: bool,
        q: &str,
        limit: i64,
    ) -> Result<Vec<QuestHit>> {
        Ok(sqlx::query_as(
            "SELECT p.slug AS project, i.number, i.title, i.state FROM issues i
             JOIN projects p ON p.id = i.project_id
             WHERE i.title ILIKE $1
               AND ($3 OR EXISTS (SELECT 1 FROM project_members m
                                WHERE m.project_id = p.id AND m.user_id = $2 AND m.role <> 'guest'))
             ORDER BY (i.state = 'open') DESC, i.created_at DESC LIMIT $4",
        )
        .bind(like(q))
        .bind(viewer)
        .bind(viewer_admin)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Merge requests in repositories the viewer may read.
    pub async fn search_mrs(
        &self,
        viewer: i64,
        viewer_admin: bool,
        q: &str,
        limit: i64,
    ) -> Result<Vec<MrHit>> {
        Ok(sqlx::query_as(
            "SELECT p.slug AS owner, r.name AS repo, m.number, m.title, m.state FROM merge_requests m
             JOIN repositories r ON r.id = m.repo_id JOIN projects p ON p.id = r.project_id
             WHERE m.title ILIKE $1
               AND ($3 OR r.visibility = 'public'
                    OR EXISTS (SELECT 1 FROM project_members pm
                         WHERE pm.project_id = p.id AND pm.user_id = $2 AND pm.role <> 'guest'))
             ORDER BY (m.state = 'open') DESC, m.created_at DESC LIMIT $4",
        )
        .bind(like(q))
        .bind(viewer)
        .bind(viewer_admin)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn like_escapes_wildcards() {
        assert_eq!(super::like("a%b_c\\"), "%a\\%b\\_c\\\\%");
    }
}
