use party::Rating;
use party::blocklist::{self, PendingReport};
use party::review::{self, PendingPrompt};
use topcoat::context::Cx;

use super::error::AdminError;
use crate::auth::{WebRole, db_pool, require_role};

pub const QUEUE_PAGE_SIZE: i64 = 25;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptQueue {
    pub rating: Option<Rating>,
    pub page: i64,
    pub total: i64,
    pub items: Vec<PendingPrompt>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GifQueue {
    pub page: i64,
    pub total: i64,
    pub items: Vec<PendingReport>,
}

fn offset(page: i64) -> i64 {
    page.max(1).saturating_sub(1).saturating_mul(QUEUE_PAGE_SIZE)
}

pub async fn prompt_queue(
    cx: &Cx,
    rating: Option<Rating>,
    page: i64,
) -> Result<PromptQueue, AdminError> {
    require_role(cx, WebRole::Operator).await?;
    let pool = db_pool(cx)?;

    let items =
        review::pending(pool, rating, None, QUEUE_PAGE_SIZE, offset(page)).await?;
    let total = review::pending_count(pool, rating, None).await?;

    Ok(PromptQueue { rating, page: page.max(1), total, items })
}

pub async fn promote_prompt(
    cx: &Cx,
    id: i64,
    revision: &str,
) -> Result<(), AdminError> {
    require_role(cx, WebRole::Operator).await?;
    let pool = db_pool(cx)?;

    review::promote(pool, id, revision).await?;

    Ok(())
}

pub async fn reject_prompt(
    cx: &Cx,
    id: i64,
    revision: &str,
) -> Result<(), AdminError> {
    require_role(cx, WebRole::Operator).await?;
    let pool = db_pool(cx)?;

    Ok(review::reject(pool, id, revision).await?)
}

pub async fn gif_queue(cx: &Cx, page: i64) -> Result<GifQueue, AdminError> {
    require_role(cx, WebRole::Operator).await?;
    let pool = db_pool(cx)?;

    let items = blocklist::list_pending(pool, QUEUE_PAGE_SIZE, offset(page)).await?;
    let total = blocklist::pending_count(pool).await?;

    Ok(GifQueue { page: page.max(1), total, items })
}

pub async fn confirm_gif(cx: &Cx, url: &str) -> Result<(), AdminError> {
    require_role(cx, WebRole::Operator).await?;
    let pool = db_pool(cx)?;

    if blocklist::confirm(pool, url).await? {
        Ok(())
    } else {
        Err(AdminError::Party("that report is no longer pending".to_owned()))
    }
}

pub async fn unblock_gif(cx: &Cx, url: &str) -> Result<(), AdminError> {
    require_role(cx, WebRole::Operator).await?;
    let pool = db_pool(cx)?;

    if blocklist::unblock(pool, url).await? {
        Ok(())
    } else {
        Err(AdminError::Party("that GIF is not on the blocklist".to_owned()))
    }
}
