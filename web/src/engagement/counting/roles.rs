use counting::settings::{self, TimeoutRole, UniqueRoleKind};
use topcoat::context::Cx;

use super::{counting_error, whole};
use crate::auth::db_pool;
use crate::engagement::error::EngagementError;
use crate::engagement::form::form_args;
use crate::engagement::games::{parse_channel, zayden_guild};
use crate::engagement::parse::parse_snowflake;
use crate::engagement::roles as shared;
use crate::guild::editor;
use crate::guild::seat::ZAYDEN_ONLY;

form_args! {
    UniqueRolesForm { guild, channel_id, last_counter_role_id, ruiner_role_id }
}

form_args! {
    TimeoutForm { guild, channel_id, role_id, fails, window_minutes, minutes }
}

const DEFAULT_FAILS: i64 = 3;
const DEFAULT_WINDOW_MINUTES: i64 = 1440;
const DEFAULT_MINUTES: i64 = 60;

pub(super) async fn check_role(
    cx: &Cx,
    guild: &str,
    guild_id: i64,
    role: u64,
) -> Result<(), EngagementError> {
    shared::check_role(cx, guild, guild_id, ZAYDEN_ONLY, role).await.map_err(
        |error| {
            if matches!(error, EngagementError::RoleNeedManageRoles) {
                EngagementError::CountingNeedManageRoles
            } else if matches!(error, EngagementError::RoleUnsafe) {
                EngagementError::CountingUnsafeRole
            } else if matches!(
                error,
                EngagementError::RoleAboveBot | EngagementError::RoleAboveMember
            ) {
                EngagementError::CountingRoleTooHigh
            } else {
                error
            }
        },
    )
}

fn optional_role(raw: &str) -> Result<Option<u64>, EngagementError> {
    if raw.trim().is_empty() {
        Ok(None)
    } else {
        parse_snowflake("role id", raw).map(Some)
    }
}

pub async fn save_counting_unique_roles(
    cx: &Cx,
    form: &UniqueRolesForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    let wanted = [
        (UniqueRoleKind::LastCounter, optional_role(&form.last_counter_role_id)?),
        (UniqueRoleKind::Ruiner, optional_role(&form.ruiner_role_id)?),
    ];
    let stored = settings::load(pool, channel)
        .await
        .map_err(counting_error)?
        .filter(|config| config.guild_id == guild_id)
        .ok_or(EngagementError::ChannelNotListed)?;

    let by = editor(cx).await?;
    for (kind, role) in wanted {
        let current = match kind {
            UniqueRoleKind::LastCounter => stored.last_counter_role_id,
            UniqueRoleKind::Ruiner => stored.ruiner_role_id,
        };
        let role = role.map(u64::cast_signed);
        if role == current {
            continue;
        }
        if let Some(role) = role {
            check_role(cx, &form.guild, guild_id, role.cast_unsigned()).await?;
        }
        settings::set_unique_role(pool, guild_id, channel, kind, role, by)
            .await
            .map_err(counting_error)?;
    }

    Ok(())
}

fn ranged(raw: &str, empty: i64, max: i64) -> Result<i64, EngagementError> {
    if raw.trim().is_empty() {
        return Ok(empty);
    }
    whole(raw, EngagementError::CountingTimeout)
        .ok()
        .filter(|value| (1..=max).contains(value))
        .ok_or(EngagementError::CountingTimeout)
}

pub fn parse_timeout(
    fails: &str,
    window_minutes: &str,
    minutes: &str,
    role_id: i64,
) -> Result<TimeoutRole, EngagementError> {
    let fails = ranged(fails, DEFAULT_FAILS, 50)?;
    let window = ranged(window_minutes, DEFAULT_WINDOW_MINUTES, 43_200)?;
    let secs = ranged(minutes, DEFAULT_MINUTES, 43_200)?;

    Ok(TimeoutRole {
        role_id,
        fails: i16::try_from(fails)
            .map_err(|_e| EngagementError::CountingTimeout)?,
        window_secs: i32::try_from(window * 60)
            .map_err(|_e| EngagementError::CountingTimeout)?,
        secs: i32::try_from(secs * 60)
            .map_err(|_e| EngagementError::CountingTimeout)?,
    })
}

pub async fn save_counting_timeout_role(
    cx: &Cx,
    form: &TimeoutForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    let role = match optional_role(&form.role_id)? {
        None => None,
        Some(role) => {
            let parsed = parse_timeout(
                &form.fails,
                &form.window_minutes,
                &form.minutes,
                role.cast_signed(),
            )?;
            check_role(cx, &form.guild, guild_id, role).await?;
            Some(parsed)
        },
    };

    settings::set_timeout_role(pool, guild_id, channel, role, editor(cx).await?)
        .await
        .map_err(counting_error)?;

    Ok(())
}
