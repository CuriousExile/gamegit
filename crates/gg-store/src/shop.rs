//! Shop: admin-stocked items bought with gold held in escrow until fulfilled or refunded.

use chrono::{DateTime, Utc};
use serde_json::json;

use crate::{
    Account, NewTxn, Result, Store, StoreError, TxnKind, audit::audit_in, ledger::post_txn_in,
};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ShopItem {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub icon: Vec<String>,
    pub price: i64,
    pub stock: Option<i32>,
    pub per_user_limit: Option<i32>,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct NewItem {
    pub name: String,
    pub description: String,
    pub icon: Vec<String>,
    pub price: i64,
    pub stock: Option<i32>,
    pub per_user_limit: Option<i32>,
    pub active: bool,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Purchase {
    pub id: i64,
    pub item_id: i64,
    pub user_id: i64,
    pub price: i64,
    pub state: String,
    pub note: String,
    pub created_at: DateTime<Utc>,
    pub decided_at: Option<DateTime<Utc>>,
    pub decided_by: Option<i64>,
}

impl Store {
    pub async fn shop_items(&self, include_inactive: bool) -> Result<Vec<ShopItem>> {
        Ok(sqlx::query_as(
            "SELECT * FROM shop_items WHERE active OR $1 ORDER BY price, lower(name), id",
        )
        .bind(include_inactive)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn shop_item(&self, id: i64) -> Result<Option<ShopItem>> {
        Ok(sqlx::query_as("SELECT * FROM shop_items WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    pub async fn create_item(&self, it: &NewItem, admin_id: i64) -> Result<ShopItem> {
        let mut tx = self.pool.begin().await?;
        let item: ShopItem = sqlx::query_as(
            "INSERT INTO shop_items (name, description, icon, price, stock, per_user_limit, active)
             VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING *",
        )
        .bind(&it.name)
        .bind(&it.description)
        .bind(&it.icon)
        .bind(it.price)
        .bind(it.stock)
        .bind(it.per_user_limit)
        .bind(it.active)
        .fetch_one(&mut *tx)
        .await?;
        audit_in(
            &mut tx,
            Some(admin_id),
            "shop.item_create",
            json!({ "item": item.id, "name": it.name, "price": it.price }),
        )
        .await?;
        tx.commit().await?;
        Ok(item)
    }

    /// Replaces an item's fields. Existing purchases keep the price they paid.
    pub async fn update_item(&self, id: i64, it: &NewItem, admin_id: i64) -> Result<ShopItem> {
        let mut tx = self.pool.begin().await?;
        let item: ShopItem = sqlx::query_as(
            "UPDATE shop_items SET name = $2, description = $3, icon = $4, price = $5, stock = $6,
                per_user_limit = $7, active = $8, updated_at = now() WHERE id = $1 RETURNING *",
        )
        .bind(id)
        .bind(&it.name)
        .bind(&it.description)
        .bind(&it.icon)
        .bind(it.price)
        .bind(it.stock)
        .bind(it.per_user_limit)
        .bind(it.active)
        .fetch_one(&mut *tx)
        .await?;
        audit_in(
            &mut tx,
            Some(admin_id),
            "shop.item_update",
            json!({ "item": id, "price": it.price, "active": it.active }),
        )
        .await?;
        tx.commit().await?;
        Ok(item)
    }

    /// Buys one item: `Invalid("inactive")`, `Conflict("sold_out" | "limit")`, or
    /// `InsufficientFunds` when the wallet can't pay (a negative wallet never can).
    pub async fn buy(&self, item_id: i64, user_id: i64) -> Result<Purchase> {
        let mut tx = self.pool.begin().await?;
        let item: ShopItem = sqlx::query_as("SELECT * FROM shop_items WHERE id = $1 FOR UPDATE")
            .bind(item_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| StoreError::Invalid("unknown item".into()))?;
        if !item.active {
            return Err(StoreError::Invalid("inactive".into()));
        }
        if item.stock == Some(0) {
            return Err(StoreError::Conflict("sold_out".into()));
        }
        if let Some(limit) = item.per_user_limit {
            let have: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM purchases WHERE item_id = $1 AND user_id = $2 AND state <> 'refunded'",
            )
            .bind(item_id)
            .bind(user_id)
            .fetch_one(&mut *tx)
            .await?;
            if have >= limit as i64 {
                return Err(StoreError::Conflict("limit".into()));
            }
        }
        let p: Purchase = sqlx::query_as(
            "INSERT INTO purchases (item_id, user_id, price) VALUES ($1,$2,$3) RETURNING *",
        )
        .bind(item_id)
        .bind(user_id)
        .bind(item.price)
        .fetch_one(&mut *tx)
        .await?;
        post_txn_in(
            &mut tx,
            &NewTxn {
                kind: TxnKind::Purchase,
                actor_id: Some(user_id),
                purchase_id: Some(p.id),
                memo: format!("bought {}", item.name),
                legs: vec![
                    (Account::wallet(user_id), -item.price),
                    (Account::shop_escrow(), item.price),
                ],
                ..Default::default()
            },
        )
        .await?;
        if item.stock.is_some() {
            sqlx::query("UPDATE shop_items SET stock = stock - 1 WHERE id = $1")
                .bind(item_id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(p)
    }

    pub async fn purchases(
        &self,
        user_id: Option<i64>,
        state: Option<&str>,
        limit: i64,
    ) -> Result<Vec<Purchase>> {
        Ok(sqlx::query_as(
            "SELECT * FROM purchases WHERE ($1::BIGINT IS NULL OR user_id = $1)
               AND ($2::TEXT IS NULL OR state = $2) ORDER BY id DESC LIMIT $3",
        )
        .bind(user_id)
        .bind(state)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn purchase(&self, id: i64) -> Result<Option<Purchase>> {
        Ok(sqlx::query_as("SELECT * FROM purchases WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Marks a pending purchase fulfilled (gold leaves escrow for good) or refunds it
    /// (gold back to the wallet, stock restored). `Conflict("decided")` otherwise.
    pub async fn decide_purchase(&self, id: i64, admin_id: i64, fulfil: bool) -> Result<Purchase> {
        let mut tx = self.pool.begin().await?;
        let p: Purchase = sqlx::query_as("SELECT * FROM purchases WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| StoreError::Invalid("unknown purchase".into()))?;
        if p.state != "pending" {
            return Err(StoreError::Conflict("decided".into()));
        }
        let (kind, to, state) = if fulfil {
            (TxnKind::Fulfil, Account::shop_spent(), "fulfilled")
        } else {
            (TxnKind::ShopRefund, Account::wallet(p.user_id), "refunded")
        };
        if !fulfil {
            sqlx::query(
                "UPDATE shop_items SET stock = stock + 1 WHERE id = $1 AND stock IS NOT NULL",
            )
            .bind(p.item_id)
            .execute(&mut *tx)
            .await?;
        }
        post_txn_in(
            &mut tx,
            &NewTxn {
                kind,
                actor_id: Some(admin_id),
                purchase_id: Some(p.id),
                memo: format!("purchase {state}"),
                legs: vec![(Account::shop_escrow(), -p.price), (to, p.price)],
                ..Default::default()
            },
        )
        .await?;
        let p: Purchase = sqlx::query_as(
            "UPDATE purchases SET state = $2, decided_at = now(), decided_by = $3 WHERE id = $1 RETURNING *",
        )
        .bind(id)
        .bind(state)
        .bind(admin_id)
        .fetch_one(&mut *tx)
        .await?;
        audit_in(
            &mut tx,
            Some(admin_id),
            if fulfil { "shop.fulfil" } else { "shop.refund" },
            json!({ "purchase": id, "user": p.user_id, "price": p.price }),
        )
        .await?;
        tx.commit().await?;
        Ok(p)
    }
}
