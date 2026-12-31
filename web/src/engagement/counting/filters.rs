use counting::filter;
use topcoat::context::Cx;
use twilight_http::request::AuditLogReason;
use twilight_model::channel::permission_overwrite::PermissionOverwriteType;
use twilight_model::guild::Permissions;
use twilight_model::http::permission_overwrite::{
    PermissionOverwrite,
    PermissionOverwriteType as HttpOverwriteType,
};
use twilight_model::id::Id;

use super::{counting_error, status_of};
use crate::auth::{db_pool, guild_client};
use crate::engagement::error::{EngagementError, server_err};
use crate::engagement::form::form_args;
use crate::engagement::games::{parse_channel, zayden_guild};
use crate::guild::editor;

const SEND: Permissions =
    Permissions::SEND_MESSAGES.union(Permissions::SEND_MESSAGES_IN_THREADS);

form_args! {
    FilterForm { guild, channel_id, pattern }
}

form_args! {
    RemoveFilterForm { guild, channel_id, filter_id }
}

form_args! {
    UnlockForm { guild, channel_id }
}

pub async fn add_counting_filter(
    cx: &Cx,
    form: &FilterForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    filter::add(pool, guild_id, channel, &form.pattern, editor(cx).await?)
        .await
        .map_err(counting_error)?;

    Ok(())
}

pub async fn remove_counting_filter(
    cx: &Cx,
    form: &RemoveFilterForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    let id = form
        .filter_id
        .trim()
        .parse::<i64>()
        .map_err(|_e| EngagementError::CountingFilterMissing)?;
    let by = editor(cx).await?;
    if !filter::remove(pool, guild_id, channel, id, by)
        .await
        .map_err(counting_error)?
    {
        return Err(EngagementError::CountingFilterMissing);
    }

    Ok(())
}

fn denied(error: &twilight_http::Error) -> EngagementError {
    let status = status_of(error);
    tracing::debug!(?status, "counting channel unlock failed");
    if status == Some(403) {
        EngagementError::CountingUnlockDenied
    } else {
        server_err(error)
    }
}

pub async fn unlock_counting_channel(
    cx: &Cx,
    form: &UnlockForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;

    let channel_ref = Id::new_checked(channel.cast_unsigned())
        .ok_or(EngagementError::TextChannel)?;
    let http = guild_client(cx, guild_id).await?;

    let found = http
        .channel(channel_ref)
        .await
        .map_err(|error| denied(&error))?
        .model()
        .await
        .map_err(server_err)?;

    let everyone = found.permission_overwrites.unwrap_or_default().into_iter().find(
        |overwrite| {
            overwrite.kind == PermissionOverwriteType::Role
                && overwrite.id.get() == guild_id.cast_unsigned()
        },
    );
    let Some(everyone) =
        everyone.filter(|overwrite| overwrite.deny.intersects(SEND))
    else {
        return Ok(());
    };

    let unlocked = PermissionOverwrite {
        allow: Some(everyone.allow),
        deny: Some(everyone.deny - SEND),
        id: everyone.id,
        kind: HttpOverwriteType::Role,
    };
    http.update_channel_permission(channel_ref, &unlocked)
        .reason("Counting channel unlocked from the dashboard")
        .await
        .map_err(|error| denied(&error))?;

    Ok(())
}
