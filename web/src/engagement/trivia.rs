use party::TriviaSettings;
use party::trivia::REVEAL_CHOICES;
use party::trivia::config::{self, Tier};
use topcoat::context::Cx;
use zayden_app::applications::Slot;

use super::counting::flag;
use super::error::EngagementError;
use super::form::form_args;
use super::party::{PartyView, resolve_seat};
use super::roles::{find_role, safe_role};
use crate::auth::{
    ChannelInfo,
    RoleInfo,
    admin_guild_id,
    app_state,
    db_pool,
    guild_admin_context,
    list_guild_channels,
    list_guild_roles,
};
use crate::guild::seat::{self, SeatView};

form_args! {
    TriviaForm { guild, bot, reveal_secs, review_channel_id, review_correct, weekly_role_id, monthly_role_id }
}

form_args! {
    TierForm { guild, bot, points, role_id }
}

form_args! {
    TierRefForm { guild, bot, points }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriviaPage {
    pub settings: TriviaSettings,
    pub tiers: Vec<Tier>,
    pub channels: Result<Vec<ChannelInfo>, String>,
    pub roles: Result<Vec<RoleInfo>, String>,
}

fn parse_positive_id(
    raw: &str,
    label: &'static str,
) -> Result<i64, EngagementError> {
    raw.trim()
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or(EngagementError::Invalid(label))
}

fn parse_optional_id(
    raw: &str,
    label: &'static str,
) -> Result<Option<i64>, EngagementError> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    parse_positive_id(raw, label).map(Some)
}

fn parse_points(raw: &str) -> Result<i32, EngagementError> {
    raw.trim()
        .parse::<i32>()
        .ok()
        .filter(|points| *points > 0)
        .ok_or(EngagementError::Invalid("points"))
}

fn parse_reveal_secs(raw: &str) -> Result<i32, EngagementError> {
    raw.trim()
        .parse::<i32>()
        .ok()
        .filter(|secs| REVEAL_CHOICES.iter().any(|(_, choice)| choice == secs))
        .ok_or(EngagementError::InvalidRevealSecs)
}

pub async fn load_trivia_page(
    cx: &Cx,
    guild: &str,
    view: &PartyView,
) -> Result<TriviaPage, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;
    let app = app_state(cx)?;
    let pool = db_pool(cx)?;

    let seats: Vec<SeatView> = seat::seats(app, guild_id)
        .await?
        .into_iter()
        .filter(|seat| seat.present)
        .collect();
    let current = seats
        .iter()
        .find(|seat| seat.slot == view.bot)
        .or_else(|| seats.first())
        .ok_or_else(|| EngagementError::BotAbsent(Slot::Zayden.name()))?;
    let slot = current.slot;

    let settings = party::settings::get(pool, guild_id, slot)
        .await
        .map_err(|e| super::party::party_error(e, None))?
        .trivia;
    let tiers = config::tiers(pool, guild_id, slot)
        .await
        .map_err(|e| super::party::party_error(e, None))?;
    let channels = list_guild_channels(cx, guild).await.map_err(|e| e.to_string());
    let roles = list_guild_roles(cx, guild).await.map_err(|e| e.to_string());

    Ok(TriviaPage { settings, tiers, channels, roles })
}

pub async fn save_trivia(cx: &Cx, form: &TriviaForm) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let pool = db_pool(cx)?;

    let settings = TriviaSettings {
        reveal_secs: parse_reveal_secs(&form.reveal_secs)?,
        review_channel_id: parse_optional_id(&form.review_channel_id, "channel")?,
        review_correct: flag(&form.review_correct)?,
        weekly_role_id: parse_optional_id(&form.weekly_role_id, "role")?,
        monthly_role_id: parse_optional_id(&form.monthly_role_id, "role")?,
    };
    let current = party::settings::get(pool, seat.guild_id, seat.slot)
        .await
        .map_err(|e| super::party::party_error(e, None))?
        .trivia;
    let changed: Vec<i64> = [
        (settings.weekly_role_id, current.weekly_role_id),
        (settings.monthly_role_id, current.monthly_role_id),
    ]
    .into_iter()
    .filter_map(|(new, old)| new.filter(|role| Some(*role) != old))
    .collect();
    ensure_assignable(cx, &form.guild, seat.guild_id, &changed).await?;

    config::save(pool, seat.guild_id, seat.slot, &settings)
        .await
        .map_err(|e| super::party::party_error(e, None))
}

pub async fn add_tier(cx: &Cx, form: &TierForm) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let pool = db_pool(cx)?;

    let tier = Tier {
        points: parse_points(&form.points)?,
        role_id: parse_positive_id(&form.role_id, "role")?,
    };

    ensure_assignable(cx, &form.guild, seat.guild_id, &[tier.role_id]).await?;

    config::add_tier(pool, seat.guild_id, seat.slot, tier)
        .await
        .map_err(|e| super::party::party_error(e, None))
}

pub async fn remove_tier(
    cx: &Cx,
    form: &TierRefForm,
) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let pool = db_pool(cx)?;
    let points = parse_points(&form.points)?;

    config::remove_tier(pool, seat.guild_id, seat.slot, points)
        .await
        .map_err(|e| super::party::party_error(e, None))?;
    Ok(())
}

async fn ensure_assignable(
    cx: &Cx,
    guild: &str,
    guild_id: i64,
    roles: &[i64],
) -> Result<(), EngagementError> {
    if roles.is_empty() {
        return Ok(());
    }
    if !guild_admin_context(cx, guild).await?.may_assign_roles {
        return Err(EngagementError::TriviaNeedManageRoles);
    }
    for role in roles {
        let found = find_role(cx, guild_id, role.cast_unsigned()).await?;
        if !safe_role(guild_id, &found) {
            return Err(EngagementError::TriviaUnsafeRole);
        }
    }
    Ok(())
}
