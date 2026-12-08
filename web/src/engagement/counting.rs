use counting::CountingError;
use counting::saves::{self, GuildSaves};
use counting::settings::{self, Added, ChannelConfig};
use counting::store::{self, ChannelRow};
use topcoat::context::Cx;

use super::error::{EngagementError, server_err};
use super::games::{
    ChannelForm,
    parse_channel,
    require_game_channel,
    zayden_guild,
    zayden_present,
};
use crate::auth::{ChannelInfo, admin_guild_id, db_pool, list_guild_channels};
use crate::guild::dto::Tier;
use crate::guild::tier::guild_server_tier;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountingPage {
    pub present: bool,
    pub pro: bool,
    pub rows: Vec<ChannelRow>,
    pub configs: Vec<ChannelConfig>,
    pub saves: GuildSaves,
    pub channels: Result<Vec<ChannelInfo>, String>,
}

fn counting_error(error: CountingError) -> EngagementError {
    match error {
        CountingError::ChannelLimitFree => EngagementError::CountingChannelsFree,
        CountingError::ChannelLimit => EngagementError::CountingChannelsFull,
        CountingError::NotCountingChannel => EngagementError::ChannelNotListed,
        other @ (CountingError::Database(_)
        | CountingError::Discord(_)
        | CountingError::Json(_)
        | CountingError::GuildOnly
        | CountingError::NotManager
        | CountingError::MissingOption(_)
        | CountingError::InvalidCustomId(_)
        | CountingError::NoCountingChannels
        | CountingError::NotEnoughSaves
        | CountingError::GuildSavesFull
        | CountingError::InvalidCap
        | CountingError::InvalidConsecutive
        | CountingError::InvalidDuration
        | CountingError::NeedManageRoles
        | CountingError::UnsafeFailRole
        | CountingError::NotInSequence
        | CountingError::CountTooLarge
        | CountingError::Unrepresentable
        | CountingError::InvalidStep
        | CountingError::InvalidCheckpoint
        | CountingError::InvalidCooldown
        | CountingError::BypassRoleLimit
        | CountingError::WebhookNeedsPro
        | CountingError::NeedManageWebhooks
        | CountingError::WebhookCreateFailed) => server_err(other),
    }
}

async fn is_pro(cx: &Cx, guild_id: i64) -> bool {
    matches!(
        guild_server_tier(cx, guild_id.cast_unsigned()).await,
        Ok(Tier::Pro | Tier::Ultra)
    )
}

pub async fn load_counting_page(
    cx: &Cx,
    guild: &str,
) -> Result<CountingPage, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;

    if !zayden_present(cx, guild_id).await? {
        return Ok(CountingPage {
            present: false,
            pro: false,
            rows: Vec::new(),
            configs: Vec::new(),
            saves: GuildSaves { quarters: 0, cap: 2 },
            channels: Ok(Vec::new()),
        });
    }

    let pool = db_pool(cx)?;
    let rows =
        store::guild_channels(pool, guild_id).await.map_err(counting_error)?;
    let configs = settings::list(pool, guild_id).await.map_err(counting_error)?;
    let saves = saves::guild(pool, guild_id).await.map_err(counting_error)?;
    let pro = is_pro(cx, guild_id).await;
    let channels = list_guild_channels(cx, guild).await.map_err(|e| e.to_string());

    Ok(CountingPage { present: true, pro, rows, configs, saves, channels })
}

pub async fn add_counting_channel(
    cx: &Cx,
    form: &ChannelForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let pool = db_pool(cx)?;

    let channel = parse_channel(&form.channel_id)?;
    require_game_channel(cx, &form.guild, channel).await?;

    let pro = is_pro(cx, guild_id).await;
    match settings::add_channel(pool, guild_id, channel, pro)
        .await
        .map_err(counting_error)?
    {
        Added::AlreadyOn => Err(EngagementError::ChannelAlreadyListed),
        Added::New | Added::Reenabled => Ok(()),
    }
}

pub async fn remove_counting_channel(
    cx: &Cx,
    form: &ChannelForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let pool = db_pool(cx)?;

    let channel = parse_channel(&form.channel_id)?;

    if settings::remove_channel(pool, guild_id, channel)
        .await
        .map_err(counting_error)?
    {
        Ok(())
    } else {
        Err(EngagementError::ChannelNotListed)
    }
}
