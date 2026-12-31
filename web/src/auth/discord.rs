use std::cmp::Reverse;
use std::sync::Arc;

use topcoat::context::Cx;
use twilight_http::Client;
use twilight_model::channel::ChannelType;
use twilight_model::channel::permission_overwrite::PermissionOverwrite;
use twilight_model::guild::Permissions;
use twilight_model::id::Id;
use twilight_model::id::marker::GuildMarker;

use super::context::{guild_client, web_state};
use super::dto::{ChannelInfo, ForumTagInfo, RoleInfo};
use super::error::{AuthError, ForeignIdError};
use super::guild::admin_guild_id;
use super::ownership::GuildIds;

pub const ANNOUNCE_PERMISSIONS: Permissions =
    Permissions::VIEW_CHANNEL.union(Permissions::SEND_MESSAGES);

#[must_use]
pub fn bearer_client(access_token: &str) -> Client {
    Client::builder().token(format!("Bearer {access_token}")).build()
}

async fn admin_discord(
    cx: &Cx,
    guild: &str,
) -> Result<(u64, Arc<Client>), AuthError> {
    let guild_id = admin_guild_id(cx, guild).await?;
    Ok((guild_id.cast_unsigned(), guild_client(cx, guild_id).await?))
}

pub async fn list_guild_channels(
    cx: &Cx,
    guild: &str,
) -> Result<Vec<ChannelInfo>, AuthError> {
    let (guild_id, http) = admin_discord(cx, guild).await?;
    fetch_guild_channels(&http, guild_id).await
}

pub async fn list_guild_roles(
    cx: &Cx,
    guild: &str,
) -> Result<Vec<RoleInfo>, AuthError> {
    let (guild_id, http) = admin_discord(cx, guild).await?;
    fetch_guild_roles(&http, guild_id).await
}

pub(crate) async fn fetch_guild_channels(
    http: &Client,
    guild_id: u64,
) -> Result<Vec<ChannelInfo>, AuthError> {
    let guild = Id::new_checked(guild_id).ok_or(AuthError::InvalidGuildId)?;
    let mut channels = http.guild_channels(guild).await?.model().await?;
    channels.sort_by_key(|c| c.position.unwrap_or_default());

    Ok(channels
        .into_iter()
        .map(|c| ChannelInfo {
            id: c.id.to_string(),
            name: c.name.unwrap_or_default(),
            kind: c.kind,
            tags: c
                .available_tags
                .unwrap_or_default()
                .into_iter()
                .map(|t| ForumTagInfo { id: t.id.to_string(), name: t.name })
                .collect(),
        })
        .collect())
}

pub(crate) async fn fetch_guild_roles(
    http: &Client,
    guild_id: u64,
) -> Result<Vec<RoleInfo>, AuthError> {
    let guild = Id::new_checked(guild_id).ok_or(AuthError::InvalidGuildId)?;
    let mut roles = http.roles(guild).await?.model().await?;
    roles.sort_by_key(|r| Reverse(r.position));

    Ok(roles
        .into_iter()
        .filter(|r| r.id.get() != guild_id)
        .map(|r| RoleInfo {
            id: r.id.to_string(),
            name: r.name,
            color: r.colors.primary_color,
        })
        .collect())
}

pub async fn ensure_guild_channel(
    cx: &Cx,
    guild_id: i64,
    channel_id: i64,
) -> Result<(), AuthError> {
    GuildIds::default().channel(Some(channel_id)).ensure_in(cx, guild_id).await
}

#[must_use]
pub fn channel_permissions(
    guild_id: u64,
    member_id: u64,
    member_roles: &[u64],
    roles: &[(u64, Permissions)],
    overwrites: &[PermissionOverwrite],
) -> Permissions {
    let held = |id: u64| id == guild_id || member_roles.contains(&id);

    let base = roles
        .iter()
        .filter(|(id, _)| held(*id))
        .fold(Permissions::empty(), |acc, (_, permissions)| acc | *permissions);

    if base.contains(Permissions::ADMINISTRATOR) {
        return Permissions::all();
    }

    let apply = |permissions: Permissions, allow: Permissions, deny: Permissions| {
        (permissions - deny) | allow
    };

    let overwrite = |id: u64| overwrites.iter().find(|o| o.id.get() == id);

    let mut permissions = base;

    if let Some(everyone) = overwrite(guild_id) {
        permissions = apply(permissions, everyone.allow, everyone.deny);
    }

    let (allow, deny) = overwrites
        .iter()
        .filter(|o| o.id.get() != guild_id && member_roles.contains(&o.id.get()))
        .fold((Permissions::empty(), Permissions::empty()), |(allow, deny), o| {
            (allow | o.allow, deny | o.deny)
        });
    permissions = apply(permissions, allow, deny);

    if let Some(member) = overwrite(member_id) {
        permissions = apply(permissions, member.allow, member.deny);
    }

    permissions
}

pub async fn ensure_bot_can_post(
    cx: &Cx,
    guild_id: i64,
    channel_id: i64,
    application_id: i64,
) -> Result<(), AuthError> {
    let Some(http) = web_state(cx)?.app_client(application_id).await else {
        tracing::warn!(
            guild_id,
            channel_id,
            application_id,
            "cannot check the delivery bot's permissions: its token is not available"
        );
        return Ok(());
    };
    let guild = Id::new_checked(guild_id.cast_unsigned())
        .ok_or(AuthError::InvalidGuildId)?;
    let channel_ref = Id::new_checked(channel_id.cast_unsigned())
        .ok_or(ForeignIdError::Channel)?;

    let bot = BotMember::fetch(&http, guild).await?;
    let channel = http.channel(channel_ref).await?.model().await?;

    let granted =
        bot.permissions_in(guild.get(), channel.permission_overwrites.as_deref());

    let missing = ANNOUNCE_PERMISSIONS - granted;
    if missing.is_empty() {
        return Ok(());
    }

    tracing::warn!(
        guild_id,
        channel_id,
        ?missing,
        "announcement channel rejected: the bot lacks permissions there"
    );

    Err(AuthError::BotCannotPost {
        bot: bot.name,
        channel: channel.name.unwrap_or_default(),
    })
}

struct BotMember {
    id: u64,
    name: String,
    member_roles: Vec<u64>,
    roles: Vec<(u64, Permissions)>,
}

impl BotMember {
    async fn fetch(
        http: &Client,
        guild: Id<GuildMarker>,
    ) -> Result<Self, AuthError> {
        let bot = http.current_user().await?.model().await?;
        let member = http.guild_member(guild, bot.id).await?.model().await?;
        let roles = http.roles(guild).await?.model().await?;

        Ok(Self {
            id: bot.id.get(),
            name: bot.name,
            member_roles: member.roles.iter().map(|id| id.get()).collect(),
            roles: roles
                .iter()
                .map(|role| (role.id.get(), role.permissions))
                .collect(),
        })
    }

    fn permissions_in(
        &self,
        guild_id: u64,
        overwrites: Option<&[PermissionOverwrite]>,
    ) -> Permissions {
        channel_permissions(
            guild_id,
            self.id,
            &self.member_roles,
            &self.roles,
            overwrites.unwrap_or_default(),
        )
    }

    fn everyone_can_view(
        &self,
        guild_id: u64,
        overwrites: Option<&[PermissionOverwrite]>,
    ) -> bool {
        // No overwrite has the id 0, so only those of @everyone apply.
        channel_permissions(
            guild_id,
            0,
            &[],
            &self.roles,
            overwrites.unwrap_or_default(),
        )
        .contains(Permissions::VIEW_CHANNEL)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogProblem {
    Missing,
    WrongKind,
    CannotPost,
    Public,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogCheck {
    pub problems: Vec<(i64, LogProblem)>,
    pub audit_log_hidden: bool,
}

pub async fn log_problems(
    cx: &Cx,
    guild_id: i64,
    application_id: i64,
    channels: &[i64],
) -> Result<LogCheck, AuthError> {
    if channels.is_empty() {
        return Ok(LogCheck::default());
    }
    let Some(http) = web_state(cx)?.app_client(application_id).await else {
        tracing::warn!(
            guild_id,
            ?channels,
            application_id,
            "cannot check the delivery bot's permissions: its token is not available"
        );
        return Ok(LogCheck::default());
    };
    let guild = Id::new_checked(guild_id.cast_unsigned())
        .ok_or(AuthError::InvalidGuildId)?;

    let bot = BotMember::fetch(&http, guild).await?;
    let listed = http.guild_channels(guild).await?.model().await?;

    let needed = ANNOUNCE_PERMISSIONS | Permissions::EMBED_LINKS;
    let mut problems = Vec::new();
    for &id in channels {
        let Some(channel) = listed.iter().find(|c| c.id.get() == id.cast_unsigned())
        else {
            problems.push((id, LogProblem::Missing));
            continue;
        };
        if !matches!(
            channel.kind,
            ChannelType::GuildText | ChannelType::GuildAnnouncement
        ) {
            problems.push((id, LogProblem::WrongKind));
            continue;
        }
        let overwrites = channel.permission_overwrites.as_deref();
        if !bot.permissions_in(guild.get(), overwrites).contains(needed) {
            problems.push((id, LogProblem::CannotPost));
        }
        if bot.everyone_can_view(guild.get(), overwrites) {
            problems.push((id, LogProblem::Public));
        }
    }
    let audit_log_hidden =
        !bot.permissions_in(guild.get(), None).contains(Permissions::VIEW_AUDIT_LOG);
    Ok(LogCheck { problems, audit_log_hidden })
}
