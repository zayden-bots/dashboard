use contracts::eligibility::RewardRules;
use levels::XpSource;
use topcoat::context::Cx;
use zayden_app::config::Area;
use zayden_app::parents::ensure_guild;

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
use crate::guild::editor;

const MAX_PERCENT: i16 = 100;
const MAX_DAYS: i16 = 365;

form_args! {
    BlockedChannelForm { guild, channel_id }
}

form_args! {
    XpSourcesForm {
        guild,
        trivia,
        arcade,
        jellyfin,
        chess,
        counting,
        voice,
        ticket,
        suggestion,
    }
}

form_args! {
    RewardRulesForm { guild, min_account_days, min_member_days }
}

impl XpSourcesForm {
    #[must_use]
    pub fn value(&self, source: XpSource) -> &str {
        match source {
            XpSource::Trivia => &self.trivia,
            XpSource::Arcade => &self.arcade,
            XpSource::Jellyfin => &self.jellyfin,
            XpSource::Chess => &self.chess,
            XpSource::Counting => &self.counting,
            XpSource::Voice => &self.voice,
            XpSource::Ticket => &self.ticket,
            XpSource::Suggestion => &self.suggestion,
        }
    }
}

fn parse_within(raw: &str, max: i16) -> Option<i16> {
    raw.trim().parse::<i16>().ok().filter(|value| (0..=max).contains(value))
}

pub fn parse_percentages(
    form: &XpSourcesForm,
) -> Result<Vec<(XpSource, i16)>, EngagementError> {
    XpSource::ALL
        .into_iter()
        .map(|source| {
            parse_within(form.value(source), MAX_PERCENT)
                .map(|percent| (source, percent))
                .ok_or(EngagementError::XpPercent(source))
        })
        .collect()
}

pub fn parse_reward_rules(
    form: &RewardRulesForm,
) -> Result<RewardRules, EngagementError> {
    let days = |raw: &str, field| {
        parse_within(raw, MAX_DAYS).ok_or(EngagementError::RewardDays(field))
    };

    Ok(RewardRules {
        min_account_days: days(&form.min_account_days, "min_account_days")?,
        min_member_days: days(&form.min_member_days, "min_member_days")?,
    })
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

    if levels::blocked::add(pool, guild_id, channel, editor(cx).await?).await? {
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

    if levels::blocked::remove(pool, guild_id, channel, editor(cx).await?).await? {
        Ok(())
    } else {
        Err(EngagementError::BlockedChannelMissing)
    }
}

pub async fn load_xp_sources(
    cx: &Cx,
    guild: &str,
) -> Result<Vec<(XpSource, i16)>, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;

    Ok(levels::percentages(db_pool(cx)?, guild_id).await?)
}

pub async fn save_xp_sources(
    cx: &Cx,
    form: &XpSourcesForm,
) -> Result<(), EngagementError> {
    let guild_id = admin_guild_id(cx, &form.guild).await?;
    let rows = parse_percentages(form)?;
    let by = editor(cx).await?;
    let mut conn = db_pool(cx)?.acquire().await?;
    levels::save_percentages(&mut conn, guild_id, &rows, by).await?;

    Ok(())
}

pub async fn load_reward_rules(
    cx: &Cx,
    guild: &str,
) -> Result<RewardRules, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;

    Ok(RewardRules::load(db_pool(cx)?, guild_id).await?)
}

pub async fn save_reward_rules(
    cx: &Cx,
    form: &RewardRulesForm,
) -> Result<(), EngagementError> {
    let guild_id = admin_guild_id(cx, &form.guild).await?;
    let rules = parse_reward_rules(form)?;
    let by = editor(cx).await?;

    let mut tx = db_pool(cx)?.begin().await?;
    Area::new("Rewards").lock(&mut tx, guild_id).await?;
    ensure_guild(&mut *tx, guild_id).await?;
    let old = RewardRules::load(&mut *tx, guild_id).await?;
    rules.save(&mut tx, guild_id, by).await?;
    if rules.min_account_days < old.min_account_days {
        milestones::tasks::resync_guild(&mut tx, guild_id).await?;
    }
    tx.commit().await?;

    Ok(())
}
