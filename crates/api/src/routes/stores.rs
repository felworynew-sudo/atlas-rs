//! /api/stores — филиалы
use crate::{
    auth::AuthContext,
    error::{AppError, AppResult},
    AppState,
};
use axum::{
    extract::{Path, State},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::FromRow;
use uuid::Uuid;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", get(one).put(update).delete(remove))
        .route("/{id}/copy-catalog", post(copy_catalog))
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct StoreView {
    pub id: Uuid,
    pub name: String,
    pub address: String,
    pub auto_close_time: String,
    pub timezone: String,
    pub show_stats_on_home: bool,
    pub fiscal_provider: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreDto {
    pub name: String,
    pub address: Option<String>,
    pub auto_close_time: Option<String>,
    pub timezone: Option<String>,
    pub show_stats_on_home: Option<bool>,
    pub fiscal_provider: Option<String>,
}


fn validate(dto: &StoreDto) -> AppResult<()> {
    if dto.name.trim().is_empty() {
        return Err(AppError::BadRequest("Введите название".into()));
    }
    if let Some(t) = &dto.auto_close_time {
        let ok = t.len() == 5 && t.as_bytes()[2] == b':' && t[..2].parse::<u8>().map_or(false, |h| h < 24)
            && t[3..].parse::<u8>().map_or(false, |m| m < 60);
        if !ok {
            return Err(AppError::BadRequest("Время автозакрытия смены в формате ЧЧ:ММ".into()));
        }
    }
    if let Some(f) = &dto.fiscal_provider {
        if !["none", "light_kassa", "wipon_kassa"].contains(&f.as_str()) {
            return Err(AppError::BadRequest("Неизвестный оператор фискализации".into()));
        }
    }
    Ok(())
}

async fn list(State(s): State<AppState>, ctx: AuthContext) -> AppResult<Json<Vec<StoreView>>> {
    let rows = sqlx::query_as::<_, StoreView>("SELECT id, name, address, auto_close_time, timezone, show_stats_on_home, fiscal_provider FROM stores WHERE organization_id = $1 AND deleted_at IS NULL ORDER BY created_at")
    .bind(ctx.org_id)
    .fetch_all(&s.pool)
    .await?;
    Ok(Json(rows))
}

async fn one(State(s): State<AppState>, ctx: AuthContext, Path(id): Path<Uuid>) -> AppResult<Json<StoreView>> {
    let row = sqlx::query_as::<_, StoreView>("SELECT id, name, address, auto_close_time, timezone, show_stats_on_home, fiscal_provider FROM stores WHERE id = $1 AND organization_id = $2 AND deleted_at IS NULL")
    .bind(id)
    .bind(ctx.org_id)
    .fetch_optional(&s.pool)
    .await?
    .ok_or_else(|| AppError::NotFound("Филиал не найден".into()))?;
    Ok(Json(row))
}

async fn create(State(s): State<AppState>, ctx: AuthContext, Json(dto): Json<StoreDto>) -> AppResult<Json<StoreView>> {
    ctx.require("settings.edit")?;
    validate(&dto)?;
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO stores (id, organization_id, name, address, auto_close_time, timezone, show_stats_on_home, fiscal_provider) \
         VALUES ($1,$2,$3,$4,COALESCE($5,'00:00'),COALESCE($6,'Europe/Moscow'),COALESCE($7,true),COALESCE($8,'none'))",
    )
    .bind(id)
    .bind(ctx.org_id)
    .bind(dto.name.trim())
    .bind(dto.address.unwrap_or_default())
    .bind(dto.auto_close_time)
    .bind(dto.timezone)
    .bind(dto.show_stats_on_home)
    .bind(dto.fiscal_provider)
    .execute(&s.pool)
    .await?;
    one(State(s), ctx, Path(id)).await
}

async fn update(
    State(s): State<AppState>,
    ctx: AuthContext,
    Path(id): Path<Uuid>,
    Json(dto): Json<StoreDto>,
) -> AppResult<Json<StoreView>> {
    ctx.require("settings.edit")?;
    validate(&dto)?;
    let res = sqlx::query(
        "UPDATE stores SET name=$3, address=COALESCE($4,address), auto_close_time=COALESCE($5,auto_close_time), \
         timezone=COALESCE($6,timezone), show_stats_on_home=COALESCE($7,show_stats_on_home), \
         fiscal_provider=COALESCE($8,fiscal_provider) \
         WHERE id=$1 AND organization_id=$2 AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(ctx.org_id)
    .bind(dto.name.trim())
    .bind(dto.address)
    .bind(dto.auto_close_time)
    .bind(dto.timezone)
    .bind(dto.show_stats_on_home)
    .bind(dto.fiscal_provider)
    .execute(&s.pool)
    .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("Филиал не найден".into()));
    }
    one(State(s), ctx, Path(id)).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyCatalogDto {
    /// Существующий филиал-получатель. Если не указан — создаётся новый по name/address.
    pub target_store_id: Option<Uuid>,
    pub name: Option<String>,
    pub address: Option<String>,
    /// Копировать цены продажи (по умолчанию да).
    pub copy_prices: Option<bool>,
    /// Копировать доступность товаров в филиале (по умолчанию да).
    pub copy_active: Option<bool>,
    /// Копировать ручные цены ценовых категорий для этого филиала (по умолчанию да).
    pub copy_price_types: Option<bool>,
}

/// Скопировать каталог филиала: строки product_stores (доступность и цена продажи)
/// и ручные цены ценовых категорий. Существующий филиал-получатель перезаписывается,
/// новый — создаётся и сразу получает каталог. Товары вне источника не трогаем.
async fn copy_catalog(
    State(s): State<AppState>,
    ctx: AuthContext,
    Path(source_id): Path<Uuid>,
    Json(dto): Json<CopyCatalogDto>,
) -> AppResult<Json<Value>> {
    ctx.require("settings.edit")?;

    let source: Option<(String,)> = sqlx::query_as(
        "SELECT name FROM stores WHERE id=$1 AND organization_id=$2 AND deleted_at IS NULL",
    )
    .bind(source_id)
    .bind(ctx.org_id)
    .fetch_optional(&s.pool)
    .await?;
    let Some((source_name,)) = source else {
        return Err(AppError::NotFound("Филиал-источник не найден".into()));
    };

    let mut tx = s.pool.begin().await?;
    let target_id = match dto.target_store_id {
        Some(id) => {
            if id == source_id {
                return Err(AppError::BadRequest("Нельзя копировать каталог в тот же филиал".into()));
            }
            let (exists,): (i64,) = sqlx::query_as(
                "SELECT count(*) FROM stores WHERE id=$1 AND organization_id=$2 AND deleted_at IS NULL",
            )
            .bind(id)
            .bind(ctx.org_id)
            .fetch_one(&mut *tx)
            .await?;
            if exists == 0 {
                return Err(AppError::NotFound("Филиал-получатель не найден".into()));
            }
            id
        }
        None => {
            let name = dto.name.as_deref().map(str::trim).unwrap_or("");
            if name.is_empty() {
                return Err(AppError::BadRequest("Укажите название нового филиала".into()));
            }
            let id = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO stores (id, organization_id, name, address, auto_close_time, timezone) \
                 VALUES ($1,$2,$3,$4,'06:00','Europe/Moscow')",
            )
            .bind(id)
            .bind(ctx.org_id)
            .bind(name)
            .bind(dto.address.as_deref().unwrap_or(""))
            .execute(&mut *tx)
            .await?;
            id
        }
    };

    let copy_prices = dto.copy_prices.unwrap_or(true);
    let copy_active = dto.copy_active.unwrap_or(true);
    let copied_products = sqlx::query(
        "INSERT INTO product_stores (product_id, store_id, active, sale_price) \
         SELECT ps.product_id, $2, \
                CASE WHEN $3 THEN ps.active ELSE true END, \
                CASE WHEN $4 THEN ps.sale_price ELSE 0 END \
         FROM product_stores ps \
         JOIN products p ON p.id = ps.product_id AND p.organization_id = $5 AND p.deleted_at IS NULL \
         WHERE ps.store_id = $1 \
         ON CONFLICT (product_id, store_id) DO UPDATE SET \
           active = CASE WHEN $3 THEN EXCLUDED.active ELSE product_stores.active END, \
           sale_price = CASE WHEN $4 THEN EXCLUDED.sale_price ELSE product_stores.sale_price END",
    )
    .bind(source_id)
    .bind(target_id)
    .bind(copy_active)
    .bind(copy_prices)
    .bind(ctx.org_id)
    .execute(&mut *tx)
    .await?
    .rows_affected();

    let copy_price_types = dto.copy_price_types.unwrap_or(true);
    let copied_price_types = if copy_price_types {
        sqlx::query(
            "INSERT INTO product_price_type_prices (price_type_id, product_id, store_id, price) \
             SELECT price_type_id, product_id, $2, price FROM product_price_type_prices WHERE store_id = $1 \
             ON CONFLICT (price_type_id, product_id, store_id) DO UPDATE SET price = EXCLUDED.price",
        )
        .bind(source_id)
        .bind(target_id)
        .execute(&mut *tx)
        .await?
        .rows_affected()
    } else {
        0
    };

    let target: (String,) = sqlx::query_as("SELECT name FROM stores WHERE id=$1")
        .bind(target_id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;

    crate::events::log(
        &s.pool,
        ctx.org_id,
        None,
        ctx.user_id,
        "catalog_copied",
        &format!(
            "Каталог «{}» скопирован в «{}»: товаров {}, цен категорий {}",
            source_name, target.0, copied_products, copied_price_types
        ),
    )
    .await;

    Ok(Json(json!({
        "sourceStoreId": source_id,
        "targetStoreId": target_id,
        "sourceName": source_name,
        "targetName": target.0,
        "products": copied_products,
        "priceTypePrices": copied_price_types,
    })))
}

async fn remove(State(s): State<AppState>, ctx: AuthContext, Path(id): Path<Uuid>) -> AppResult<Json<serde_json::Value>> {
    ctx.require("settings.edit")?;
    let (count,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM stores WHERE organization_id=$1 AND deleted_at IS NULL")
            .bind(ctx.org_id)
            .fetch_one(&s.pool)
            .await?;
    if count <= 1 {
        return Err(AppError::BadRequest("Нельзя удалить последний филиал".into()));
    }
    let res = sqlx::query("UPDATE stores SET deleted_at = now() WHERE id=$1 AND organization_id=$2 AND deleted_at IS NULL")
        .bind(id)
        .bind(ctx.org_id)
        .execute(&s.pool)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("Филиал не найден".into()));
    }
    Ok(Json(serde_json::json!({ "success": true })))
}
