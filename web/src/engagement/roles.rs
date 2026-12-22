use topcoat::context::Cx;
use twilight_model::guild::Role;
use twilight_model::id::Id;
use twilight_model::id::marker::UserMarker;
use zayden_app::applications::{ApplicationStore, Slot};
use zayden_core::roles::{RoleFacts, RoleRefusal, ceiling, refusal};

use super::error::{EngagementError, server_err};
use crate::auth::{
    GuildAccess,
    RoleInfo,
    app_state,
    current_user_id,
    guild_admin_context,
    guild_client,
};
use crate::guild::seat;

#[must_use]
pub fn role_facts(role: &Role) -> RoleFacts {
    let edge = if role.position < 0 { i16::MIN } else { i16::MAX };
    RoleFacts {
        id: role.id.get(),
        position: i16::try_from(role.position).unwrap_or(edge),
        managed: role.managed,
        permissions: role.permissions.bits(),
    }
}

const fn refused(refusal: RoleRefusal) -> EngagementError {
    match refusal {
        RoleRefusal::Unknown => EngagementError::CountingUnknownRole,
        RoleRefusal::Unsafe => EngagementError::RoleUnsafe,
        RoleRefusal::AboveBot => EngagementError::RoleAboveBot,
        RoleRefusal::AboveMember => EngagementError::RoleAboveMember,
        RoleRefusal::NeedManageRoles => EngagementError::RoleNeedManageRoles,
        RoleRefusal::BotNeedsManageRoles => EngagementError::RoleRefused(refusal),
    }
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

pub(super) struct ListedRoles {
    pub assignable: Vec<RoleInfo>,
    pub unassignable: Vec<RoleInfo>,
}

/// The guild's roles, highest first.
pub(super) async fn listed_roles(
    cx: &Cx,
    guild_id: i64,
) -> Result<ListedRoles, EngagementError> {
    let guild = Id::new_checked(guild_id.cast_unsigned())
        .ok_or(EngagementError::Invalid("guild id"))?;
    let http = guild_client(cx, guild_id).await?;
    let mut roles = http.roles(guild).await?.model().await?;
    roles.sort_by_key(|role| std::cmp::Reverse(role.position));

    let mut listed =
        ListedRoles { assignable: Vec::new(), unassignable: Vec::new() };
    for role in &roles {
        let info = RoleInfo {
            id: role.id.to_string(),
            name: role.name.clone(),
            color: role.colors.primary_color,
        };
        let facts = role_facts(role);
        if refusal(guild_id.cast_unsigned(), &facts, i16::MAX, None).is_none() {
            listed.assignable.push(info);
        } else {
            listed.unassignable.push(info);
        }
    }

    Ok(listed)
}

async fn bot_user_id(
    cx: &Cx,
    http: &twilight_http::Client,
    guild_id: i64,
    slot: Slot,
) -> Result<Id<UserMarker>, EngagementError> {
    if slot == Slot::Zayden {
        return Ok(http.current_user().await?.model().await?.id);
    }

    let app = app_state(cx)?;
    let seat = seat::seat(app, guild_id, slot).await?;
    let user = ApplicationStore::bot_user_id(&app.db, seat.application_id)
        .await
        .map_err(server_err)?
        .ok_or_else(|| EngagementError::BotAbsent(slot.name()))?;

    Id::new_checked(user.cast_unsigned()).ok_or(EngagementError::Invalid("user id"))
}

/// Whether the bot of `slot` may hand out the role and the caller may set that up.
///
/// Fails with `RoleNeedManageRoles`, `CountingUnknownRole`, `RoleUnsafe`,
/// `RoleAboveBot` or `RoleAboveMember`.
pub async fn check_role(
    cx: &Cx,
    guild: &str,
    guild_id: i64,
    slot: Slot,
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

    let found = role_facts(find_role_in(&all, role)?);
    // An unsafe role is refused before anyone's own roles are looked up.
    if let Some(refusal) = refusal(guild_id.cast_unsigned(), &found, i16::MAX, None)
    {
        return Err(refused(refusal));
    }
    let facts: Vec<RoleFacts> = all.iter().map(role_facts).collect();

    let bot = bot_user_id(cx, &http, guild_id, slot).await?;
    let bot_member = http.guild_member(guild_ref, bot).await?.model().await?;
    let bot_roles: Vec<u64> = bot_member.roles.iter().map(|id| id.get()).collect();

    let mut invoker_ceiling = None;
    if context.access == GuildAccess::Member {
        let owner = http.guild(guild_ref).await?.model().await?.owner_id;
        let user = current_user_id(cx).await?.cast_unsigned();
        if owner.get() != user {
            let user_ref =
                Id::new_checked(user).ok_or(EngagementError::Invalid("user id"))?;
            let member =
                http.guild_member(guild_ref, user_ref).await?.model().await?;
            let held: Vec<u64> = member.roles.iter().map(|id| id.get()).collect();
            invoker_ceiling = Some(ceiling(&held, &facts));
        }
    }

    refusal(
        guild_id.cast_unsigned(),
        &found,
        ceiling(&bot_roles, &facts),
        invoker_ceiling,
    )
    .map_or(Ok(()), |refusal| Err(refused(refusal)))
}
