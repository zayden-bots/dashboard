use topcoat::context::Cx;

use super::error::EngagementError;
use super::form::form_args;
use super::parse::usable_id;
use crate::auth::{
    ChannelInfo,
    GuildIds,
    admin_guild_id,
    db_pool,
    list_guild_channels,
};

form_args! {
    BlockedChannelForm { guild, channel_id }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockedChannelsView {
    pub blocked: Vec<String>,
    pub channels: Vec<ChannelInfo>,
}

fn parse_channel_id(raw: &str) -> Result<i64, EngagementError> {
    let id = raw
        .trim()
        .parse::<u64>()
        .map_err(|_e| EngagementError::Invalid("channel id"))?;

    i64::try_from(usable_id("channel id", id)?.get())
        .map_err(|_e| EngagementError::Invalid("channel id"))
}

/// The channels excluded from XP plus the guild's channels for the picker and
/// names. A failed channel listing reads as an empty one.
pub async fn load_blocked_channels(
    cx: &Cx,
    guild: &str,
) -> Result<BlockedChannelsView, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;
    let pool = db_pool(cx)?;

    let blocked = levels::blocked::list(pool, guild_id)
        .await?
        .into_iter()
        .map(|id| id.to_string())
        .collect();
    let channels = list_guild_channels(cx, guild).await.unwrap_or_default();

    Ok(BlockedChannelsView { blocked, channels })
}

pub async fn add_blocked_channel(
    cx: &Cx,
    form: &BlockedChannelForm,
) -> Result<(), EngagementError> {
    let guild_id = admin_guild_id(cx, &form.guild).await?;
    let pool = db_pool(cx)?;
    let channel = parse_channel_id(&form.channel_id)?;

    GuildIds::default().channel(Some(channel)).ensure_in(cx, guild_id).await?;

    if levels::blocked::add(pool, guild_id, channel).await? {
        Ok(())
    } else {
        Err(EngagementError::BlockedChannelListed)
    }
}

pub async fn remove_blocked_channel(
    cx: &Cx,
    form: &BlockedChannelForm,
) -> Result<(), EngagementError> {
    let guild_id = admin_guild_id(cx, &form.guild).await?;
    let pool = db_pool(cx)?;
    let channel = parse_channel_id(&form.channel_id)?;

    if levels::blocked::remove(pool, guild_id, channel).await? {
        Ok(())
    } else {
        Err(EngagementError::BlockedChannelMissing)
    }
}
