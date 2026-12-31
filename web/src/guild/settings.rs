use honeypot::{GuildId, HoneypotConfig, HoneypotSettings};
use topcoat::context::Cx;
use twilight_model::channel::ChannelType;
use twilight_model::id::Id;
use zayden_app::config::{MarketSettingsRow, MusicSettingsRow};
use zayden_app::mod_log::{Editor, Source};
use zayden_app::state::AppState as ZaydenAppState;

use super::access::{admin_app, editor};
use super::error::{GuildError, server_err};
use super::form::form_args;
use super::logs::{parse_choice, save_log_choices};
use super::parse::{parse_flag, parse_id, parse_max_partners, parse_role};
use super::seat::ZAYDEN_ONLY;
use crate::auth::{
    AuthError,
    ForeignIdError,
    GuildIds,
    guild_client,
    list_guild_channels,
};
use crate::engagement::EngagementError;
use crate::engagement::roles::check_role;
use crate::form::fold;

form_args! {
    ChannelSettingsForm {
        guild,
        rules_channel_id,
        general_channel_id,
        spoiler_channel_id,
    }
}

form_args! {
    RoleSettingsForm { guild, artist_role_id, sleep_role_id, verified_role_id }
}

form_args! {
    ServerSettingsForm {
        guild,
        rules_channel_id,
        general_channel_id,
        spoiler_channel_id,
        artist_role_id,
        sleep_role_id,
        verified_role_id,
    }
}

form_args! {
    TempVoiceSettingsForm { guild, temp_voice_category, temp_voice_creator_channel }
}

form_args! {
    CreatorChannelForm { guild, temp_voice_category }
}

form_args! {
    PersistentRoleForm { guild, role_id }
}

form_args! {
    FamilySettingsForm { guild, max_partners }
}

form_args! {
    MusicSettingsForm {
        guild,
        dj_role_id,
        auto_disconnect_secs,
        announce_now_playing,
        announce_channel_id,
    }
}

form_args! {
    HoneypotSettingsForm {
        guild,
        channel_id,
        exempt_admins,
        exempt_role_id,
        purge_seconds,
        points,
    }
}

form_args! {
    ModerationSettingsForm { guild, reset_lifted_bans }
}

form_args! {
    AiSettingsForm { guild, enabled, channel_id }
}

form_args! {
    LfgSettingsForm {
        guild,
        lfg_channel_id,
        lfg_role_id,
        lfg_scheduled_thread_id,
    }
}

form_args! {
    MarketplaceSettingsForm {
        guild,
        forum_id,
        trader_role_id,
        log_channel_id,
        report_channel_id,
        report_role_id,
        min_member_days,
        daily_posts,
        trial_mode,
    }
}

/// A forum tag that marketplace posts can get.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarketTag {
    /// Its key in the settings.
    pub key: &'static str,
    pub field: &'static str,
    pub label: &'static str,
}

const fn tag(
    key: &'static str,
    field: &'static str,
    label: &'static str,
) -> MarketTag {
    MarketTag { key, field, label }
}

pub const MARKET_TAGS: [MarketTag; 13] = [
    tag("sell", "tag_sell", "Selling"),
    tag("trade", "tag_trade", "Trading"),
    tag("buy", "tag_buy", "Buying"),
    tag("available", "tag_available", "Available"),
    tag("pending", "tag_pending", "Pending"),
    tag("closed", "tag_closed", "Closed"),
    tag("region:north_america", "tag_north_america", "North America"),
    tag("region:latin_america", "tag_latin_america", "Latin America"),
    tag("region:europe", "tag_europe", "Europe"),
    tag("region:middle_east", "tag_middle_east", "Middle East"),
    tag("region:africa", "tag_africa", "Africa"),
    tag("region:asia", "tag_asia", "Asia"),
    tag("region:oceania", "tag_oceania", "Oceania"),
];

pub type MarketTagIds = [String; MARKET_TAGS.len()];

pub fn read_marketplace_form(
    pairs: Vec<(String, String)>,
) -> Result<(MarketplaceSettingsForm, MarketTagIds), GuildError> {
    let (tags, rest) =
        pairs.into_iter().partition(|(name, _)| name.starts_with("tag_"));
    Ok((
        MarketplaceSettingsForm::from_pairs(rest)?,
        fold(tags, MARKET_TAGS.map(|tag| tag.field))?,
    ))
}

pub const CREATOR_CHANNEL_NAME: &str = "\u{2795} Creator Channel";

/// The limit the column itself checks.
pub const MAX_PERSISTENT_ROLES: usize = 10;

type ChannelIds = [Option<i64>; 3];
type RoleIds = [Option<i64>; 3];

fn channel_ids(rules: &str, general: &str, spoiler: &str) -> ChannelIds {
    [parse_id(rules), parse_id(general), parse_id(spoiler)]
}

fn role_ids(artist: &str, sleep: &str, verified: &str) -> RoleIds {
    [parse_id(artist), parse_id(sleep), parse_id(verified)]
}

async fn check_verified_role(
    cx: &Cx,
    app: &ZaydenAppState,
    guild: &str,
    guild_id: i64,
    [_, _, verified]: RoleIds,
) -> Result<(), GuildError> {
    let stored = app.settings.roles.get(guild_id).await.map_err(server_err)?;
    if verified == stored.verified_role_id {
        return Ok(());
    }
    check_handed_out(cx, guild, guild_id, verified, GuildError::VerifiedRole).await
}

async fn check_handed_out(
    cx: &Cx,
    guild: &str,
    guild_id: i64,
    role: Option<i64>,
    refused: fn(String) -> GuildError,
) -> Result<(), GuildError> {
    let Some(role) = role else {
        return Ok(());
    };
    check_role(cx, guild, guild_id, ZAYDEN_ONLY, role.cast_unsigned()).await.map_err(
        |error| {
            if let EngagementError::Auth(auth) = error {
                GuildError::Auth(auth)
            } else if let EngagementError::Guild(inner) = error {
                inner
            } else if matches!(error, EngagementError::Server(_)) {
                server_err(error)
            } else {
                refused(error.to_string())
            }
        },
    )
}

async fn write_channels(
    app: &ZaydenAppState,
    guild_id: i64,
    by: Editor,
    [rules, general, spoiler]: ChannelIds,
) -> Result<(), sqlx::Error> {
    app.settings
        .channels
        .update(guild_id, by, |p| {
            p.rules_channel_id = rules;
            p.general_channel_id = general;
            p.spoiler_channel_id = spoiler;
        })
        .await
        .map(|_| ())
}

async fn write_roles(
    app: &ZaydenAppState,
    guild_id: i64,
    by: Editor,
    [artist, sleep, verified]: RoleIds,
) -> Result<(), sqlx::Error> {
    app.settings
        .roles
        .update(guild_id, by, |p| {
            p.artist_role_id = artist;
            p.sleep_role_id = sleep;
            p.verified_role_id = verified;
        })
        .await
        .map(|_| ())
}

pub async fn save_channel_settings(
    cx: &Cx,
    form: &ChannelSettingsForm,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let channels = channel_ids(
        &form.rules_channel_id,
        &form.general_channel_id,
        &form.spoiler_channel_id,
    );

    channels
        .iter()
        .fold(GuildIds::default(), |ids, id| ids.channel(*id))
        .ensure_in(cx, guild_id)
        .await?;

    write_channels(app, guild_id, editor(cx).await?, channels)
        .await
        .map_err(server_err)
}

pub async fn save_role_settings(
    cx: &Cx,
    form: &RoleSettingsForm,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let roles =
        role_ids(&form.artist_role_id, &form.sleep_role_id, &form.verified_role_id);

    roles
        .iter()
        .fold(GuildIds::default(), |ids, id| ids.role(*id))
        .ensure_in(cx, guild_id)
        .await?;
    check_verified_role(cx, app, &form.guild, guild_id, roles).await?;

    write_roles(app, guild_id, editor(cx).await?, roles).await.map_err(server_err)
}

pub async fn save_server_settings(
    cx: &Cx,
    form: &ServerSettingsForm,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let channels = channel_ids(
        &form.rules_channel_id,
        &form.general_channel_id,
        &form.spoiler_channel_id,
    );
    let roles =
        role_ids(&form.artist_role_id, &form.sleep_role_id, &form.verified_role_id);

    let ids = channels.iter().fold(GuildIds::default(), |ids, id| ids.channel(*id));
    roles.iter().fold(ids, |ids, id| ids.role(*id)).ensure_in(cx, guild_id).await?;
    check_verified_role(cx, app, &form.guild, guild_id, roles).await?;

    let by = editor(cx).await?;
    write_channels(app, guild_id, by, channels).await.map_err(server_err)?;
    write_roles(app, guild_id, by, roles).await.map_err(|e| {
        GuildError::PartlySaved {
            saved: "The channels",
            unsaved: "the roles",
            reason: e.to_string(),
        }
    })
}

pub async fn save_temp_voice_settings(
    cx: &Cx,
    form: &TempVoiceSettingsForm,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let category = parse_id(&form.temp_voice_category);
    let creator_channel = parse_id(&form.temp_voice_creator_channel);

    GuildIds::default()
        .channel(category)
        .channel(creator_channel)
        .ensure_in(cx, guild_id)
        .await?;

    app.settings
        .temp_voice
        .update(guild_id, editor(cx).await?, |p| {
            p.temp_voice_category = category;
            p.temp_voice_creator_channel = creator_channel;
        })
        .await
        .map(|_| ())
        .map_err(server_err)
}

pub async fn create_temp_voice_creator_channel(
    cx: &Cx,
    form: &CreatorChannelForm,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let category = parse_id(&form.temp_voice_category)
        .and_then(|id| Id::new_checked(id.cast_unsigned()));
    let Some(category) = category else {
        return Err(GuildError::NoCategory);
    };

    GuildIds::default()
        .channel(Some(category.get().cast_signed()))
        .ensure_in(cx, guild_id)
        .await?;

    let guild_ref = Id::new_checked(guild_id.cast_unsigned())
        .ok_or(AuthError::InvalidGuildId)?;

    let by = editor(cx).await?;
    let channel = guild_client(cx, guild_id)
        .await?
        .create_guild_channel(guild_ref, CREATOR_CHANNEL_NAME)
        .kind(ChannelType::GuildVoice)
        .parent_id(category)
        .await?
        .model()
        .await?;

    app.settings
        .temp_voice
        .update(guild_id, by, |p| {
            p.temp_voice_category = Some(category.get().cast_signed());
            p.temp_voice_creator_channel = Some(channel.id.get().cast_signed());
        })
        .await
        .map(|_| ())
        .map_err(server_err)
}

pub async fn add_persistent_role(
    cx: &Cx,
    form: &PersistentRoleForm,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let role = parse_role(&form.role_id)?.cast_signed();
    // Discord leaves @everyone, whose id is the guild's, out of a member's roles.
    if role == guild_id {
        return Err(GuildError::InvalidRole);
    }

    let stored = app.settings.temp_voice.get(guild_id).await.map_err(server_err)?;
    if stored.persistent_role_ids.contains(&role) {
        return Err(GuildError::DuplicatePersistentRole);
    }
    if stored.persistent_role_ids.len() >= MAX_PERSISTENT_ROLES {
        return Err(GuildError::TooManyPersistentRoles(MAX_PERSISTENT_ROLES));
    }

    GuildIds::default().role(Some(role)).ensure_in(cx, guild_id).await?;

    app.settings
        .temp_voice
        .update(guild_id, editor(cx).await?, |p| {
            if !p.persistent_role_ids.contains(&role) {
                p.persistent_role_ids.push(role);
            }
        })
        .await
        .map(|_| ())
        .map_err(server_err)
}

pub async fn remove_persistent_role(
    cx: &Cx,
    form: &PersistentRoleForm,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let role = parse_role(&form.role_id)?.cast_signed();

    let stored = app.settings.temp_voice.get(guild_id).await.map_err(server_err)?;
    if !stored.persistent_role_ids.contains(&role) {
        return Err(GuildError::RoleNotPersistent);
    }

    app.settings
        .temp_voice
        .update(guild_id, editor(cx).await?, |p| {
            p.persistent_role_ids.retain(|id| *id != role);
        })
        .await
        .map(|_| ())
        .map_err(server_err)
}

pub async fn save_family_settings(
    cx: &Cx,
    form: &FamilySettingsForm,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let max_partners = parse_max_partners(&form.max_partners)?;

    app.settings
        .family
        .update(guild_id, editor(cx).await?, |p| {
            p.max_partners = max_partners;
        })
        .await
        .map(|_| ())
        .map_err(server_err)
}

pub async fn save_music_settings(
    cx: &Cx,
    form: &MusicSettingsForm,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let auto_disconnect_secs =
        MusicSettingsRow::parse_auto_disconnect_secs(&form.auto_disconnect_secs);
    let announce_now_playing = parse_flag(&form.announce_now_playing);
    let dj_role_id = parse_id(&form.dj_role_id);
    let announce_channel_id = parse_id(&form.announce_channel_id);

    GuildIds::default()
        .role(dj_role_id)
        .channel(announce_channel_id)
        .ensure_in(cx, guild_id)
        .await?;

    app.settings
        .music
        .update(guild_id, editor(cx).await?, |p| {
            p.dj_role_id = dj_role_id;
            p.auto_disconnect_secs = auto_disconnect_secs;
            p.announce_now_playing = announce_now_playing;
            p.announce_channel_id = announce_channel_id;
        })
        .await
        .map(|_| ())
        .map_err(server_err)
}

pub async fn save_honeypot_settings(
    cx: &Cx,
    form: &HoneypotSettingsForm,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let config = HoneypotConfig::from_form(
        &form.channel_id,
        parse_flag(&form.exempt_admins),
        &form.exempt_role_id,
        &form.purge_seconds,
        &form.points,
    )
    .map_err(server_err)?;

    GuildIds::default()
        .channel(config.channel_id.map(|id| id.get().cast_signed()))
        .role(config.exempt_role_id.map(|id| id.get().cast_signed()))
        .ensure_in(cx, guild_id)
        .await?;

    HoneypotSettings::save(
        &app.settings.honeypot,
        GuildId::new(guild_id.cast_unsigned()),
        editor(cx).await?,
        config,
    )
    .await
    .map(|_| ())
    .map_err(server_err)
}

pub async fn save_moderation_settings(
    cx: &Cx,
    form: &ModerationSettingsForm,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;
    let reset_lifted_bans = parse_flag(&form.reset_lifted_bans);

    app.settings
        .moderation
        .update(guild_id, editor(cx).await?, |p| {
            p.reset_lifted_bans = reset_lifted_bans;
        })
        .await
        .map(|_| ())
        .map_err(server_err)
}

async fn offered_tags(
    cx: &Cx,
    guild: &str,
    forum: Option<i64>,
) -> Result<Vec<i64>, GuildError> {
    let Some(forum) = forum else {
        return Ok(Vec::new());
    };
    let forum = list_guild_channels(cx, guild)
        .await?
        .into_iter()
        .filter(|channel| channel.kind == ChannelType::GuildForum)
        .find(|channel| parse_id(&channel.id) == Some(forum))
        .ok_or(AuthError::ForeignId(ForeignIdError::Channel))?;
    Ok(forum.tags.iter().filter_map(|tag| parse_id(&tag.id)).collect())
}

pub async fn save_marketplace_settings(
    cx: &Cx,
    form: &MarketplaceSettingsForm,
    tags: &MarketTagIds,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let forum_id = parse_id(&form.forum_id);
    let trader_role_id = parse_id(&form.trader_role_id);
    let log_channel = parse_choice("log_channel_id", &form.log_channel_id, true)?;
    let report_channel =
        parse_choice("report_channel_id", &form.report_channel_id, false)?;
    let report_role_id = parse_id(&form.report_role_id);

    GuildIds::default()
        .role(trader_role_id)
        .role(report_role_id)
        .ensure_in(cx, guild_id)
        .await?;
    let offered = offered_tags(cx, &form.guild, forum_id).await?;
    let stored = app.settings.market.get(guild_id).await.map_err(server_err)?;
    // Those of an earlier forum go, and the bot finds the new ones by name.
    let (tags, others): (Vec<_>, Vec<_>) = MARKET_TAGS
        .iter()
        .zip(tags)
        .filter_map(|(tag, id)| Some((tag, parse_id(id)?)))
        .partition(|(_, id)| offered.contains(id));
    let picked =
        others.iter().find(|(tag, id)| stored.tags.get(tag.key) != Some(id));
    if let Some((tag, _)) = picked {
        return Err(GuildError::OtherForumTag(tag.field));
    }
    if trader_role_id != stored.trader_role_id {
        let refused = GuildError::TraderRole;
        check_handed_out(cx, &form.guild, guild_id, trader_role_id, refused).await?;
    }

    let by = editor(cx).await?;
    save_log_choices(cx, app, guild_id, &[
        ("log_channel_id", Source::Marketplace, log_channel),
        ("report_channel_id", Source::MarketplaceReports, report_channel),
    ])
    .await?;

    app.settings
        .market
        .update(guild_id, by, |p| {
            p.forum_id = forum_id;
            p.trader_role_id = trader_role_id;
            p.report_role_id = report_role_id;
            p.min_member_days =
                MarketSettingsRow::parse_min_member_days(&form.min_member_days);
            p.daily_posts = MarketSettingsRow::parse_daily_posts(&form.daily_posts);
            p.trial_mode = parse_flag(&form.trial_mode);
            p.tags.0 =
                tags.into_iter().map(|(tag, id)| (tag.key.to_owned(), id)).collect();
        })
        .await
        .map(|_| ())
        .map_err(|e| GuildError::PartlySaved {
            saved: "The log channel settings",
            unsaved: "the other settings",
            reason: e.to_string(),
        })
}

pub async fn save_ai_settings(
    cx: &Cx,
    form: &AiSettingsForm,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let enabled = parse_flag(&form.enabled);
    let channel_id = parse_id(&form.channel_id);

    GuildIds::default().channel(channel_id).ensure_in(cx, guild_id).await?;

    app.settings
        .ai
        .update(guild_id, editor(cx).await?, |p| {
            p.enabled = enabled;
            p.channel_id = channel_id;
        })
        .await
        .map(|_| ())
        .map_err(server_err)
}

pub async fn save_lfg_settings(
    cx: &Cx,
    form: &LfgSettingsForm,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let channel_id = parse_id(&form.lfg_channel_id);
    let role_id = parse_id(&form.lfg_role_id);
    let scheduled_thread_id = parse_id(&form.lfg_scheduled_thread_id);

    GuildIds::default()
        .channel(channel_id)
        .role(role_id)
        .thread(scheduled_thread_id)
        .ensure_in(cx, guild_id)
        .await?;

    app.settings
        .lfg
        .update(guild_id, editor(cx).await?, |p| {
            p.lfg_channel_id = channel_id;
            p.lfg_role_id = role_id;
            p.lfg_scheduled_thread_id = scheduled_thread_id;
        })
        .await
        .map(|_| ())
        .map_err(server_err)
}
