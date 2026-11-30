//! The shop: items, purchases, fulfilment and refunds (spec 6.5).

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use gg_store::{
    StoreError, User,
    shop::{NewItem, Purchase, ShopItem},
};
use serde::{Deserialize, Serialize};

use super::mrs::{UserRef, Users};
use crate::{auth::CurrentUser, error::ApiError, game, state::AppState};

#[derive(Serialize)]
pub struct ItemDto {
    id: i64,
    name: String,
    description: String,
    icon: Vec<String>,
    price: i64,
    stock: Option<i32>,
    per_user_limit: Option<i32>,
    active: bool,
}

impl From<ShopItem> for ItemDto {
    fn from(i: ShopItem) -> Self {
        ItemDto {
            id: i.id,
            name: i.name,
            description: i.description,
            icon: i.icon,
            price: i.price,
            stock: i.stock,
            per_user_limit: i.per_user_limit,
            active: i.active,
        }
    }
}

#[derive(Serialize)]
pub struct ItemRef {
    id: i64,
    name: String,
    icon: Vec<String>,
}

#[derive(Serialize)]
pub struct PurchaseDto {
    id: i64,
    item: Option<ItemRef>,
    user: Option<UserRef>,
    price: i64,
    state: String,
    created_at: DateTime<Utc>,
    decided_at: Option<DateTime<Utc>>,
}

fn admin_only(u: &User) -> Result<(), ApiError> {
    if u.is_admin {
        Ok(())
    } else {
        Err(ApiError::forbidden("administrators only"))
    }
}

fn shop_error(e: StoreError) -> ApiError {
    let c = |code: &'static str, m: &str| ApiError::new(StatusCode::CONFLICT, code, m);
    match e {
        StoreError::Conflict(x) if x == "sold_out" => c("sold_out", "this item is sold out"),
        StoreError::Conflict(x) if x == "limit" => {
            c("limit", "you already have as many of these as allowed")
        }
        StoreError::Conflict(x) if x == "decided" => {
            c("decided", "this purchase was already fulfilled or refunded")
        }
        StoreError::Invalid(x) if x == "inactive" => ApiError::new(
            StatusCode::BAD_REQUEST,
            "inactive",
            "this item is not for sale",
        ),
        StoreError::Invalid(x) if x.starts_with("unknown") => ApiError::not_found(),
        other => other.into(),
    }
}

async fn purchase_dto(
    st: &AppState,
    p: Purchase,
    users: &mut Users,
) -> Result<PurchaseDto, ApiError> {
    Ok(PurchaseDto {
        item: st.store.shop_item(p.item_id).await?.map(|i| ItemRef {
            id: i.id,
            name: i.name,
            icon: i.icon,
        }),
        user: users.get(st, p.user_id).await?,
        id: p.id,
        price: p.price,
        state: p.state,
        created_at: p.created_at,
        decided_at: p.decided_at,
    })
}

pub async fn items(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
) -> Result<Json<Vec<ItemDto>>, ApiError> {
    Ok(Json(
        st.store
            .shop_items(u.is_admin)
            .await?
            .into_iter()
            .map(ItemDto::from)
            .collect(),
    ))
}

#[derive(Deserialize)]
pub struct ItemReq {
    name: Option<String>,
    description: Option<String>,
    icon: Option<Vec<String>>,
    price: Option<i64>,
    #[serde(default, deserialize_with = "super::issues::double")]
    stock: Option<Option<i32>>,
    #[serde(default, deserialize_with = "super::issues::double")]
    per_user_limit: Option<Option<i32>>,
    active: Option<bool>,
}

fn apply(base: NewItem, r: ItemReq) -> Result<NewItem, ApiError> {
    let it = NewItem {
        name: r.name.map(|n| n.trim().to_string()).unwrap_or(base.name),
        description: r.description.unwrap_or(base.description),
        icon: r.icon.unwrap_or(base.icon),
        price: r.price.unwrap_or(base.price),
        stock: r.stock.unwrap_or(base.stock),
        per_user_limit: r.per_user_limit.unwrap_or(base.per_user_limit),
        active: r.active.unwrap_or(base.active),
    };
    let n = it.name.chars().count();
    if n == 0 || n > 100 {
        return Err(ApiError::bad_request("item names are 1-100 characters"));
    }
    if it.description.len() > 4096 {
        return Err(ApiError::bad_request("descriptions are at most 4 KiB"));
    }
    game::validate_icon(&it.icon)?;
    if !(1..=gg_store::MAX_BOUNTY).contains(&it.price) {
        return Err(ApiError::bad_request("price must be at least 1 gold"));
    }
    if it.stock.is_some_and(|s| s < 0) {
        return Err(ApiError::bad_request("stock cannot be negative"));
    }
    if it.per_user_limit.is_some_and(|l| l < 1) {
        return Err(ApiError::bad_request("a per-user limit is at least 1"));
    }
    Ok(it)
}

pub async fn create_item(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Json(req): Json<ItemReq>,
) -> Result<(StatusCode, Json<ItemDto>), ApiError> {
    admin_only(&u)?;
    if req.name.is_none() || req.icon.is_none() || req.price.is_none() {
        return Err(ApiError::bad_request("name, icon and price are required"));
    }
    let it = apply(
        NewItem {
            name: String::new(),
            description: String::new(),
            icon: Vec::new(),
            price: 0,
            stock: None,
            per_user_limit: None,
            active: true,
        },
        req,
    )?;
    let item = st.store.create_item(&it, u.id).await?;
    Ok((StatusCode::CREATED, Json(item.into())))
}

pub async fn update_item(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<i64>,
    Json(req): Json<ItemReq>,
) -> Result<Json<ItemDto>, ApiError> {
    admin_only(&u)?;
    let cur = st
        .store
        .shop_item(id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let it = apply(
        NewItem {
            name: cur.name,
            description: cur.description,
            icon: cur.icon,
            price: cur.price,
            stock: cur.stock,
            per_user_limit: cur.per_user_limit,
            active: cur.active,
        },
        req,
    )?;
    Ok(Json(st.store.update_item(id, &it, u.id).await?.into()))
}

pub async fn buy(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<i64>,
) -> Result<(StatusCode, Json<PurchaseDto>), ApiError> {
    let p = st.store.buy(id, u.id).await.map_err(shop_error)?;
    Ok((
        StatusCode::CREATED,
        Json(purchase_dto(&st, p, &mut Users::default()).await?),
    ))
}

#[derive(Deserialize)]
pub struct PurchasesQ {
    #[serde(default)]
    all: Option<String>,
    state: Option<String>,
}

pub async fn purchases(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Query(q): Query<PurchasesQ>,
) -> Result<Json<Vec<PurchaseDto>>, ApiError> {
    let all = q.all.as_deref().is_some_and(|a| a == "1" || a == "true");
    if all {
        admin_only(&u)?;
    }
    if let Some(s) = q.state.as_deref()
        && !["pending", "fulfilled", "refunded"].contains(&s)
    {
        return Err(ApiError::bad_request("unknown purchase state"));
    }
    let rows = st
        .store
        .purchases((!all).then_some(u.id), q.state.as_deref(), 200)
        .await?;
    let mut users = Users::default();
    let mut out = Vec::with_capacity(rows.len());
    for p in rows {
        out.push(purchase_dto(&st, p, &mut users).await?);
    }
    Ok(Json(out))
}

async fn decide(
    st: AppState,
    u: User,
    id: i64,
    fulfil: bool,
) -> Result<Json<PurchaseDto>, ApiError> {
    admin_only(&u)?;
    let p = st
        .store
        .decide_purchase(id, u.id, fulfil)
        .await
        .map_err(shop_error)?;
    Ok(Json(purchase_dto(&st, p, &mut Users::default()).await?))
}

pub async fn fulfil(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<i64>,
) -> Result<Json<PurchaseDto>, ApiError> {
    decide(st, u, id, true).await
}

pub async fn refund(
    State(st): State<AppState>,
    CurrentUser(u): CurrentUser,
    Path(id): Path<i64>,
) -> Result<Json<PurchaseDto>, ApiError> {
    decide(st, u, id, false).await
}
