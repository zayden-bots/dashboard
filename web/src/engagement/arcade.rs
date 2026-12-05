use arcade::ArcadeError;
use arcade::counting::{self, CountingRow};
use arcade::settings::{self, ArcadeConfig};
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

pub const MAX_PIE_CHANNELS: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArcadePage {
    pub present: bool,
    pub config: ArcadeConfig,
    pub counting: Option<CountingRow>,
    pub channels: Result<Vec<ChannelInfo>, String>,
}

form_args! {
    PieRateForm { guild, rate }
}

fn arcade_error(error: ArcadeError) -> EngagementError {
    match error {
        ArcadeError::TooManyPieChannels => EngagementError::PieChannelsFull,
        ArcadeError::InvalidRate => EngagementError::PieRate,
        other @ (ArcadeError::Database(_)
        | ArcadeError::Discord(_)
        | ArcadeError::Json(_)
        | ArcadeError::GuildOnly
        | ArcadeError::NotManager
        | ArcadeError::MissingOption(_)
        | ArcadeError::InvalidCustomId(_)
        | ArcadeError::NotALetter
        | ArcadeError::NotYourGame
        | ArcadeError::AlreadyGuessed
        | ArcadeError::GameOver
        | ArcadeError::GameExpired
        | ArcadeError::NoWords
        | ArcadeError::ScrambleRunning
        | ArcadeError::PieTaken
        | ArcadeError::NotRanked
        | ArcadeError::CountingNotSetUp) => server_err(other),
    }
}

pub fn parse_rate(raw: &str) -> Result<i64, EngagementError> {
    raw.trim()
        .parse::<i64>()
        .ok()
        .filter(|rate| (0..=100).contains(rate))
        .ok_or(EngagementError::PieRate)
}

pub async fn load_arcade_page(
    cx: &Cx,
    guild: &str,
) -> Result<ArcadePage, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;

    if !zayden_present(cx, guild_id).await? {
        return Ok(ArcadePage {
            present: false,
            config: ArcadeConfig::default(),
            counting: None,
            channels: Ok(Vec::new()),
        });
    }

    let pool = db_pool(cx)?;
    let config = settings::load(pool, guild_id).await.map_err(arcade_error)?;
    let counting = counting::get(pool, guild_id).await.map_err(arcade_error)?;
    let channels = list_guild_channels(cx, guild).await.map_err(|e| e.to_string());

    Ok(ArcadePage { present: true, config, counting, channels })
}

pub async fn add_pie_channel(
    cx: &Cx,
    form: &ChannelForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let pool = db_pool(cx)?;

    let channel = parse_channel(&form.channel_id)?;
    require_game_channel(cx, &form.guild, channel).await?;

    let config = settings::load(pool, guild_id).await.map_err(arcade_error)?;
    if config.pie_channel_ids.contains(&channel) {
        return Err(EngagementError::ChannelAlreadyListed);
    }

    settings::add_pie_channel(pool, guild_id, channel)
        .await
        .map_err(arcade_error)?;

    Ok(())
}

pub async fn remove_pie_channel(
    cx: &Cx,
    form: &ChannelForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let pool = db_pool(cx)?;

    let channel = parse_channel(&form.channel_id)?;

    let config = settings::load(pool, guild_id).await.map_err(arcade_error)?;
    if !config.pie_channel_ids.contains(&channel) {
        return Err(EngagementError::ChannelNotListed);
    }

    settings::remove_pie_channel(pool, guild_id, channel)
        .await
        .map_err(arcade_error)?;

    Ok(())
}

pub async fn save_pie_rate(
    cx: &Cx,
    form: &PieRateForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let pool = db_pool(cx)?;

    let rate = parse_rate(&form.rate)?;

    settings::set_pie_rate(pool, guild_id, rate).await.map_err(arcade_error)
}

pub async fn save_counting(
    cx: &Cx,
    form: &ChannelForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let pool = db_pool(cx)?;

    let channel = parse_channel(&form.channel_id)?;
    require_game_channel(cx, &form.guild, channel).await?;

    counting::set_channel(pool, guild_id, channel).await.map_err(arcade_error)
}

pub async fn counting_off(cx: &Cx, form: &GuildForm) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let pool = db_pool(cx)?;

    counting::disable(pool, guild_id).await.map_err(arcade_error)
}
