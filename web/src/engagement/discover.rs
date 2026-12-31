use discover::DiscoverError;
use discover::settings::{self, DiscoverSettings};
use topcoat::context::Cx;

use super::error::{EngagementError, server_err};
use super::form::form_args;
use super::games::{
    ChannelForm,
    GuildForm,
    parse_channel,
    require_game_channel,
    zayden_guild,
    zayden_present,
};
use crate::auth::{ChannelInfo, admin_guild_id, db_pool, list_guild_channels};
use crate::guild::editor;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverPage {
    pub present: bool,
    pub settings: DiscoverSettings,
    pub channels: Result<Vec<ChannelInfo>, String>,
}

form_args! {
    ChessForm { guild, channel_id, hour }
}

fn discover_error(error: DiscoverError) -> EngagementError {
    match error {
        DiscoverError::InvalidHour => EngagementError::ChessHour,
        other @ (DiscoverError::Database(_)
        | DiscoverError::Discord(_)
        | DiscoverError::Contract(_)
        | DiscoverError::Render(_)
        | DiscoverError::Fetch { .. }
        | DiscoverError::GuildOnly
        | DiscoverError::NotManager
        | DiscoverError::MissingOption(_)
        | DiscoverError::InvalidCustomId(_)
        | DiscoverError::ChessBusy) => server_err(other),
    }
}

pub fn parse_hour(raw: &str) -> Result<i16, EngagementError> {
    let hour = raw.trim().parse::<i64>().map_err(|_e| EngagementError::ChessHour)?;

    settings::validate_hour(hour).map_err(|_e| EngagementError::ChessHour)
}

pub async fn load_discover_page(
    cx: &Cx,
    guild: &str,
) -> Result<DiscoverPage, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;

    if !zayden_present(cx, guild_id).await? {
        return Ok(DiscoverPage {
            present: false,
            settings: DiscoverSettings::empty(guild_id),
            channels: Ok(Vec::new()),
        });
    }

    let pool = db_pool(cx)?;
    let settings = settings::get(pool, guild_id).await.map_err(discover_error)?;
    let channels = list_guild_channels(cx, guild).await.map_err(|e| e.to_string());

    Ok(DiscoverPage { present: true, settings, channels })
}

pub async fn save_chess(cx: &Cx, form: &ChessForm) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let pool = db_pool(cx)?;

    let channel = parse_channel(&form.channel_id)?;
    let hour = parse_hour(&form.hour)?;
    require_game_channel(cx, &form.guild, channel).await?;

    let by = editor(cx).await?;
    settings::set_chess(pool, guild_id, channel, Some(hour), by)
        .await
        .map_err(discover_error)
}

pub async fn chess_off(cx: &Cx, form: &GuildForm) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let pool = db_pool(cx)?;

    let by = editor(cx).await?;
    settings::clear_chess(pool, guild_id, by).await.map_err(discover_error)
}

pub async fn save_freegames(
    cx: &Cx,
    form: &ChannelForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let pool = db_pool(cx)?;

    let channel = parse_channel(&form.channel_id)?;
    require_game_channel(cx, &form.guild, channel).await?;

    let by = editor(cx).await?;
    settings::set_freegames(pool, guild_id, channel, by)
        .await
        .map_err(discover_error)
}

pub async fn freegames_off(
    cx: &Cx,
    form: &GuildForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let pool = db_pool(cx)?;

    let by = editor(cx).await?;
    settings::clear_freegames(pool, guild_id, by).await.map_err(discover_error)
}
