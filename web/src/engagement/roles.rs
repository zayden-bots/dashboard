use counting::roles::below;
use topcoat::context::Cx;
use twilight_model::guild::Role;
use twilight_model::id::Id;
use zayden_core::ELEVATED_PERMISSIONS;

use super::error::EngagementError;
use crate::auth::{GuildAccess, current_user_id, guild_admin_context, guild_client};

fn position_i16(position: i64, fallback: i16) -> i16 {
    i16::try_from(position).unwrap_or(fallback)
}

#[must_use]
pub fn ceiling(member_roles: &[u64], roles: &[(u64, i64)]) -> i16 {
    member_roles
        .iter()
        .filter_map(|id| roles.iter().find(|(role, _)| role == id))
        .map(|(_, position)| position_i16(*position, i16::MIN))
        .max()
        .unwrap_or(0)
}

pub fn find_role_in(roles: &[Role], role: u64) -> Result<&Role, EngagementError> {
    roles
        .iter()
        .find(|found| found.id.get() == role)
        .ok_or(EngagementError::CountingUnknownRole)
}

pub async fn find_role(
    cx: &Cx,
    guild_id: i64,
    role: u64,
) -> Result<Role, EngagementError> {
    let guild = Id::new_checked(guild_id.cast_unsigned())
        .ok_or(EngagementError::Invalid("guild id"))?;
    let http = guild_client(cx, guild_id).await?;
    let roles = http.roles(guild).await?.model().await?;

    find_role_in(&roles, role).cloned()
}

// serenity's `Permissions` is not a dependency of the dashboard, so this mirrors
// `zayden_core::is_safe_role`; tests/engagement_roles.rs checks they agree.
#[must_use]
pub const fn safe_role(guild_id: i64, role: &Role) -> bool {
    role.id.get() != guild_id.cast_unsigned()
        && !role.managed
        && role.permissions.bits() & ELEVATED_PERMISSIONS.bits() == 0
}

/// Fails with the role-specific refusal: `RoleNeedManageRoles`,
/// `RoleUnsafe`, `RoleAboveBot` or `RoleAboveMember`.
pub async fn check_role(
    cx: &Cx,
    guild: &str,
    guild_id: i64,
    role: u64,
) -> Result<(), EngagementError> {
    let context = guild_admin_context(cx, guild).await?;
    if !context.may_assign_roles {
        return Err(EngagementError::RoleNeedManageRoles);
    }

    let http = guild_client(cx, guild_id).await?;
    let guild_ref = Id::new_checked(guild_id.cast_unsigned())
        .ok_or(EngagementError::Invalid("guild id"))?;
    let all = http.roles(guild_ref).await?.model().await?;

    let found = find_role_in(&all, role)?;
    if !safe_role(guild_id, found) {
        return Err(EngagementError::RoleUnsafe);
    }
    let target = position_i16(found.position, i16::MAX);
    let positions: Vec<(u64, i64)> =
        all.iter().map(|r| (r.id.get(), r.position)).collect();

    let bot = http.current_user().await?.model().await?;
    let bot_member = http.guild_member(guild_ref, bot.id).await?.model().await?;
    let bot_roles: Vec<u64> = bot_member.roles.iter().map(|id| id.get()).collect();
    if !below(target, ceiling(&bot_roles, &positions)) {
        return Err(EngagementError::RoleAboveBot);
    }

    if context.access == GuildAccess::Member {
        let owner = http.guild(guild_ref).await?.model().await?.owner_id;
        let user = current_user_id(cx).await?.cast_unsigned();
        if owner.get() != user {
            let user_ref =
                Id::new_checked(user).ok_or(EngagementError::Invalid("user id"))?;
            let member =
                http.guild_member(guild_ref, user_ref).await?.model().await?;
            let roles: Vec<u64> = member.roles.iter().map(|id| id.get()).collect();
            if !below(target, ceiling(&roles, &positions)) {
                return Err(EngagementError::RoleAboveMember);
            }
        }
    }

    Ok(())
}
