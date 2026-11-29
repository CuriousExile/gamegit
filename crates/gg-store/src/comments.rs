use crate::{Comment, NewComment, Result, Store, StoreError};

const COLS: &str = "id, mr_id, author_id, parent_id, body, path, side, line, line_start, \
    commit_oid, context, resolved, suggestion_applied_oid, created_at, edited_at, deleted";

impl Store {
    /// Adds a comment. A reply's parent must be a thread root of the same merge request.
    pub async fn add_comment(&self, c: NewComment) -> Result<Comment> {
        if let Some(parent) = c.parent_id {
            match self.comment_in_mr(c.mr_id, parent).await? {
                Some(p) if p.parent_id.is_none() => {}
                Some(_) => return Err(StoreError::Invalid("replies go to the thread root".into())),
                None => return Err(StoreError::Invalid("unknown thread".into())),
            }
        }
        Ok(sqlx::query_as::<_, Comment>(&format!(
            "INSERT INTO mr_comments (mr_id, author_id, parent_id, body, path, side, line,
                line_start, commit_oid, context)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) RETURNING {COLS}"
        ))
        .bind(c.mr_id)
        .bind(c.author_id)
        .bind(c.parent_id)
        .bind(c.body)
        .bind(c.path)
        .bind(c.side)
        .bind(c.line)
        .bind(c.line_start)
        .bind(c.commit_oid)
        .bind(c.context)
        .fetch_one(&self.pool)
        .await?)
    }

    /// All comments of a merge request in creation order.
    pub async fn comments_for_mr(&self, mr_id: i64) -> Result<Vec<Comment>> {
        Ok(sqlx::query_as::<_, Comment>(&format!(
            "SELECT {COLS} FROM mr_comments WHERE mr_id = $1 ORDER BY id"
        ))
        .bind(mr_id)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The comment `id`, only if it belongs to merge request `mr_id`.
    pub async fn comment_in_mr(&self, mr_id: i64, id: i64) -> Result<Option<Comment>> {
        Ok(sqlx::query_as::<_, Comment>(&format!(
            "SELECT {COLS} FROM mr_comments WHERE mr_id = $1 AND id = $2"
        ))
        .bind(mr_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn edit_comment(&self, id: i64, body: &str) -> Result<()> {
        sqlx::query(
            "UPDATE mr_comments SET body = $2, edited_at = now() WHERE id = $1 AND NOT deleted",
        )
        .bind(id)
        .bind(body)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Soft delete: the thread structure stays, the text goes.
    pub async fn delete_comment(&self, id: i64) -> Result<()> {
        sqlx::query("UPDATE mr_comments SET deleted = true, body = '' WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_resolved(&self, root_id: i64, resolved: bool) -> Result<()> {
        sqlx::query("UPDATE mr_comments SET resolved = $2 WHERE id = $1 AND parent_id IS NULL")
            .bind(root_id)
            .bind(resolved)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn mark_suggestion_applied(&self, id: i64, commit_oid: &str) -> Result<()> {
        sqlx::query("UPDATE mr_comments SET suggestion_applied_oid = $2 WHERE id = $1")
            .bind(id)
            .bind(commit_oid)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::merge_requests::tests::{mr, setup};
    use crate::*;
    use sqlx::PgPool;

    fn general(mr_id: i64, author: i64, body: &str, parent: Option<i64>) -> NewComment {
        NewComment {
            mr_id,
            author_id: author,
            parent_id: parent,
            body: body.into(),
            ..Default::default()
        }
    }

    #[sqlx::test]
    async fn reply_parent_must_be_root(pool: PgPool) {
        let store = Store::from_pool(pool);
        let (u, r) = setup(&store).await;
        let m = mr(&store, &r, &u, "f").await;
        let other = mr(&store, &r, &u, "g").await;
        let root = store
            .add_comment(NewComment {
                path: Some("src/a.rs".into()),
                side: Some("new".into()),
                line: Some(3),
                commit_oid: Some("aa".into()),
                context: Some("x".into()),
                ..general(m.id, u.id, "root", None)
            })
            .await
            .unwrap();
        let reply = store
            .add_comment(general(m.id, u.id, "reply", Some(root.id)))
            .await
            .unwrap();
        assert_eq!(reply.parent_id, Some(root.id));
        let nested = store
            .add_comment(general(m.id, u.id, "nested", Some(reply.id)))
            .await;
        assert!(matches!(nested, Err(StoreError::Invalid(_))), "{nested:?}");
        let cross = store
            .add_comment(general(other.id, u.id, "x", Some(root.id)))
            .await;
        assert!(matches!(cross, Err(StoreError::Invalid(_))), "{cross:?}");
        assert!(
            store
                .comment_in_mr(other.id, root.id)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            store
                .comment_in_mr(m.id, root.id)
                .await
                .unwrap()
                .unwrap()
                .line,
            Some(3)
        );
        store.set_resolved(root.id, true).await.unwrap();
        store.edit_comment(reply.id, "edited").await.unwrap();
        store.mark_suggestion_applied(root.id, "cc").await.unwrap();
        store.delete_comment(reply.id).await.unwrap();
        let all = store.comments_for_mr(m.id).await.unwrap();
        assert_eq!(all.len(), 2);
        assert!(all[0].resolved);
        assert_eq!(all[0].suggestion_applied_oid.as_deref(), Some("cc"));
        assert!(all[1].deleted && all[1].edited_at.is_some());
    }
}
