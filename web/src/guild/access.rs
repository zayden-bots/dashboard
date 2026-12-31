use std::sync::Arc;

use topcoat::context::Cx;
use zayden_app::mod_log::Editor;
use zayden_app::state::AppState as ZaydenAppState;

use super::error::GuildError;
use super::seat::ZAYDEN_ONLY;
use crate::auth::{admin_guild_id, app_state, current_user_id};

pub async fn admin_app<'a>(
    cx: &'a Cx,
    guild: &str,
) -> Result<(i64, &'a Arc<ZaydenAppState>), GuildError> {
    let guild_id = admin_guild_id(cx, guild).await?;
    Ok((guild_id, app_state(cx)?))
}

pub async fn editor(cx: &Cx) -> Result<Editor, GuildError> {
    Ok(Editor { user: current_user_id(cx).await?, slot: ZAYDEN_ONLY })
}
