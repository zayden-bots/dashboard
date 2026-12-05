use topcoat::context::Cx;
use zayden_app::applications::Slot;

use super::display::TEXT_KINDS;
use super::error::EngagementError;
use super::form::form_args;
use super::parse::usable_id;
use crate::auth::{ChannelInfo, admin_guild_id, app_state, list_guild_channels};
use crate::guild::seat;

pub const CHANNELS_UNAVAILABLE: &str = "Couldn't reach Discord, so the channel list is unavailable and these settings can't be saved right now.";

form_args! {
    GuildForm { guild }
}

form_args! {
    ChannelForm { guild, channel_id }
}

pub fn parse_channel(raw: &str) -> Result<i64, EngagementError> {
    let id = raw.trim().parse::<u64>().map_err(|_e| EngagementError::TextChannel)?;
    let id =
        usable_id("channel id", id).map_err(|_e| EngagementError::TextChannel)?;

    i64::try_from(id.get()).map_err(|_e| EngagementError::TextChannel)
}

#[must_use]
pub fn is_game_channel(channels: &[ChannelInfo], channel_id: i64) -> bool {
    let wanted = channel_id.to_string();

    channels.iter().any(|info| info.id == wanted && TEXT_KINDS.contains(&info.kind))
}

pub async fn zayden_present(
    cx: &Cx,
    guild_id: i64,
) -> Result<bool, EngagementError> {
    Ok(seat::seat(app_state(cx)?, guild_id, Slot::Zayden).await?.present)
}

pub async fn zayden_guild(cx: &Cx, guild: &str) -> Result<i64, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;

    if !zayden_present(cx, guild_id).await? {
        return Err(EngagementError::BotAbsent("Zayden"));
    }

    Ok(guild_id)
}

pub async fn require_game_channel(
    cx: &Cx,
    guild: &str,
    channel_id: i64,
) -> Result<(), EngagementError> {
    let channels = list_guild_channels(cx, guild).await?;

    if is_game_channel(&channels, channel_id) {
        Ok(())
    } else {
        Err(EngagementError::TextChannel)
    }
}
