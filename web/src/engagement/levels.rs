use topcoat::context::Cx;
use twilight_model::id::Id;

use super::dto::{LeaderboardEntry, LeaderboardPage};
use super::error::EngagementError;
use super::form::form_args;
use super::parse::usable_id;
use crate::auth::{
    ChannelInfo,
    GuildIds,
    admin_guild_id,
    db_pool,
    discord_client,
    list_guild_channels,
};
use crate::guild::seat::ZAYDEN_ONLY;

form_args! {
    BlockedChannelForm { guild, channel_id }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockedChannelsView {
    pub blocked: Vec<String>,
    pub channels: Vec<ChannelInfo>,
}

pub const PAGE_SIZE: i64 = 10;

struct LevelRow {
    user_id: i64,
    total_xp: i64,
    level: i32,
    message_count: i64,
}

/// Needs guild admin access even for the global board.
pub async fn get_leaderboard(
    cx: &Cx,
    guild: &str,
    global: bool,
    page: i32,
) -> Result<LeaderboardPage, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;
    let pool = db_pool(cx)?;
    let slot = ZAYDEN_ONLY.as_str();

    let page = i64::from(page).max(1);
    let offset = (page - 1) * PAGE_SIZE;
    let limit = PAGE_SIZE + 1;

    let rows = if global {
        sqlx::query_as!(
            LevelRow,
            r#"SELECT user_id AS "user_id!", total_xp AS "total_xp!", level AS "level!", message_count AS "message_count!" FROM global_levels WHERE slot = $1 ORDER BY total_xp DESC, user_id LIMIT $2 OFFSET $3"#,
            slot,
            limit,
            offset
        )
        .fetch_all(pool)
        .await?
    } else {
        sqlx::query_as!(
            LevelRow,
            "SELECT user_id, total_xp, level, message_count FROM guild_levels WHERE slot = $1 AND guild_id = $2 ORDER BY level DESC, xp DESC LIMIT $3 OFFSET $4",
            slot,
            guild_id,
            limit,
            offset
        )
        .fetch_all(pool)
        .await?
    };

    let http = discord_client(cx)?;
    let mut entries = Vec::with_capacity(rows.len());
    for (rank, row) in (offset + 1..=offset + PAGE_SIZE).zip(&rows) {
        let user_id = row.user_id.cast_unsigned();

        let user = match Id::new_checked(user_id) {
            Some(id) => match http.user(id).await {
                Ok(resp) => resp.model().await.ok(),
                Err(_) => None,
            },
            None => None,
        };
        let (name, avatar) = match user {
            Some(user) => {
                let avatar = user.avatar.map(|hash| {
                    format!(
                        "https://cdn.discordapp.com/avatars/{user_id}/{hash}.png"
                    )
                });
                (user.global_name.unwrap_or(user.name), avatar)
            },
            None => (format!("User {user_id}"), None),
        };

        entries.push(LeaderboardEntry {
            rank,
            user_id: user_id.to_string(),
            name,
            avatar,
            level: row.level,
            xp: levels::level_for_total(row.total_xp).1,
            message_count: row.message_count,
        });
    }

    let has_next = rows.len() > entries.len();

    Ok(LeaderboardPage { entries, has_next })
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
