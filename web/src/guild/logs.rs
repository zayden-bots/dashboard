use std::collections::BTreeSet;

use topcoat::context::Cx;
use zayden_app::config::LoggingSettingsRow;
use zayden_app::mod_log::{Channels, Choice, Source};
use zayden_app::state::AppState as ZaydenAppState;
use zayden_core::mod_log::{set_channels, test};

use super::access::{admin_app, editor};
use super::error::{GuildError, server_err};
use super::form::{GuildForm, form_args};
use super::parse::parse_flag;
use super::seat::{ZAYDEN_ONLY, seat};
use crate::auth::{
    AuthError,
    ForeignIdError,
    GuildIds,
    LogCheck,
    LogProblem,
    current_user_id,
    log_problems,
};

pub const LOG_OFF: &str = "off";

form_args! {
    LogsSettingsForm {
        guild,
        all,
        infractions,
        honeypot,
        role_grants,
        tickets,
        settings,
        marketplace,
        marketplace_reports,
        server,
        members,
        joins,
        voice,
        messages,
        skip_bots,
        young_account_days,
    }
}

form_args! {
    IgnoredForm { guild, kind, id }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ignored {
    Channel,
    Role,
    Member,
}

impl Ignored {
    pub const EACH: [Self; 3] = [Self::Channel, Self::Role, Self::Member];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Channel => "channel",
            Self::Role => "role",
            Self::Member => "member",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, GuildError> {
        Self::EACH
            .into_iter()
            .find(|kind| kind.as_str() == raw)
            .ok_or(GuildError::InvalidField("kind"))
    }

    fn ids(self, row: &LoggingSettingsRow) -> &[i64] {
        match self {
            Self::Channel => &row.ignored_channel_ids,
            Self::Role => &row.ignored_role_ids,
            Self::Member => &row.ignored_user_ids,
        }
    }

    const fn ids_mut(self, row: &mut LoggingSettingsRow) -> &mut Vec<i64> {
        match self {
            Self::Channel => &mut row.ignored_channel_ids,
            Self::Role => &mut row.ignored_role_ids,
            Self::Member => &mut row.ignored_user_ids,
        }
    }
}

pub(super) fn ignored_ids(
    row: &LoggingSettingsRow,
) -> impl Iterator<Item = (Ignored, i64)> {
    Ignored::EACH
        .into_iter()
        .flat_map(|kind| kind.ids(row).iter().map(move |&id| (kind, id)))
}

fn parse_ignored_id(raw: &str) -> Result<i64, GuildError> {
    raw.trim().parse().ok().filter(|id| *id > 0).ok_or(GuildError::InvalidIgnoredId)
}

pub fn parse_young_days(raw: &str) -> Result<i32, GuildError> {
    raw.trim()
        .parse()
        .ok()
        .filter(|days| {
            (0..=LoggingSettingsRow::MAX_YOUNG_ACCOUNT_DAYS).contains(days)
        })
        .ok_or(GuildError::InvalidField("young_account_days"))
}

pub fn parse_choice(
    field: &'static str,
    raw: &str,
    may_be_off: bool,
) -> Result<Choice, GuildError> {
    match raw.trim() {
        "" => Ok(Choice::Follow),
        LOG_OFF if may_be_off => Ok(Choice::Off),
        text => text
            .parse()
            .ok()
            .filter(|id| *id > 0)
            .map(Choice::Channel)
            .ok_or(GuildError::InvalidField(field)),
    }
}

#[must_use]
pub fn choice_value(choice: Choice) -> String {
    match choice {
        Choice::Follow => String::new(),
        Choice::Off => LOG_OFF.to_owned(),
        Choice::Channel(channel) => channel.to_string(),
    }
}

pub(super) async fn channel_problems(
    cx: &Cx,
    app: &ZaydenAppState,
    guild_id: i64,
    channels: &[i64],
) -> Result<LogCheck, GuildError> {
    if channels.is_empty() {
        return Ok(LogCheck::default());
    }
    let poster = seat(app, guild_id, ZAYDEN_ONLY).await?.application_id;
    Ok(log_problems(cx, guild_id, poster, channels).await?)
}

async fn check_new_channels(
    cx: &Cx,
    app: &ZaydenAppState,
    guild_id: i64,
    picks: &[(&'static str, Source, Choice)],
) -> Result<(), GuildError> {
    let stored = Channels::load(&app.db, guild_id).await?;
    let new: Vec<(&'static str, i64)> = picks
        .iter()
        .filter(|(_, source, choice)| stored.choice(*source) != *choice)
        .filter_map(|&(field, _, choice)| match choice {
            Choice::Channel(channel) => Some((field, channel)),
            Choice::Follow | Choice::Off => None,
        })
        .collect();

    // `log_problems` passes everything when the bot's token isn't available.
    new.iter()
        .fold(GuildIds::default(), |ids, &(_, channel)| ids.channel(Some(channel)))
        .ensure_in(cx, guild_id)
        .await?;

    let channels: BTreeSet<i64> = new.iter().map(|&(_, channel)| channel).collect();
    let channels: Vec<i64> = channels.into_iter().collect();
    let problems = channel_problems(cx, app, guild_id, &channels).await?.problems;

    for (field, channel) in new {
        for &(_, problem) in problems.iter().filter(|(id, _)| *id == channel) {
            let reason = match problem {
                LogProblem::Missing => {
                    return Err(AuthError::ForeignId(ForeignIdError::Channel).into());
                },
                LogProblem::WrongKind => "pick a text or announcement channel",
                LogProblem::CannotPost => {
                    "Zayden can't post there. It needs View Channel, Send Messages \
                     and Embed Links in that channel."
                },
                LogProblem::Public => continue,
            };
            return Err(GuildError::LogChannel { field, reason });
        }
    }
    Ok(())
}

pub(super) async fn save_log_choices(
    cx: &Cx,
    app: &ZaydenAppState,
    guild_id: i64,
    picks: &[(&'static str, Source, Choice)],
) -> Result<(), GuildError> {
    check_new_channels(cx, app, guild_id, picks).await?;

    let by = current_user_id(cx).await?;
    let picks: Vec<(Source, Choice)> =
        picks.iter().map(|&(_, source, choice)| (source, choice)).collect();
    let mut tx = app.db.begin().await.map_err(server_err)?;
    set_channels(&mut tx, guild_id, ZAYDEN_ONLY, by, &picks).await?;
    tx.commit().await.map_err(server_err)
}

pub async fn save_logs_settings(
    cx: &Cx,
    form: &LogsSettingsForm,
) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let picks = [
        ("all", Source::All, parse_choice("all", &form.all, false)?),
        (
            "infractions",
            Source::Infractions,
            parse_choice("infractions", &form.infractions, true)?,
        ),
        (
            "honeypot",
            Source::Honeypot,
            parse_choice("honeypot", &form.honeypot, true)?,
        ),
        (
            "role_grants",
            Source::RoleGrants,
            parse_choice("role_grants", &form.role_grants, true)?,
        ),
        ("tickets", Source::Tickets, parse_choice("tickets", &form.tickets, true)?),
        (
            "settings",
            Source::Settings,
            parse_choice("settings", &form.settings, true)?,
        ),
        (
            "marketplace",
            Source::Marketplace,
            parse_choice("marketplace", &form.marketplace, true)?,
        ),
        (
            "marketplace_reports",
            Source::MarketplaceReports,
            parse_choice("marketplace_reports", &form.marketplace_reports, false)?,
        ),
        ("server", Source::Server, parse_choice("server", &form.server, true)?),
        ("members", Source::Members, parse_choice("members", &form.members, true)?),
        ("joins", Source::Joins, parse_choice("joins", &form.joins, false)?),
        ("voice", Source::Voice, parse_choice("voice", &form.voice, false)?),
        (
            "messages",
            Source::Messages,
            parse_choice("messages", &form.messages, false)?,
        ),
    ];
    let skip_bots = parse_flag(&form.skip_bots);
    let young_account_days = parse_young_days(&form.young_account_days)?;

    save_log_choices(cx, app, guild_id, &picks).await?;
    app.settings
        .logging
        .update(guild_id, editor(cx).await?, |row| {
            row.skip_bots = skip_bots;
            row.young_account_days = young_account_days;
        })
        .await
        .map(|_| ())
        .map_err(server_err)
}

pub async fn ignore(cx: &Cx, form: &IgnoredForm) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let kind = Ignored::parse(&form.kind)?;
    let id = parse_ignored_id(&form.id)?;
    // Discord leaves @everyone, whose id is the guild's, out of a member's roles.
    if kind == Ignored::Role && id == guild_id {
        return Err(GuildError::InvalidIgnoredId);
    }

    let stored = app.settings.logging.get(guild_id).await.map_err(server_err)?;
    if kind.ids(&stored).contains(&id) {
        return Err(GuildError::AlreadyIgnored);
    }

    // Members who have left can still be left out, so they aren't checked.
    let owned = match kind {
        Ignored::Channel => GuildIds::default().channel(Some(id)),
        Ignored::Role => GuildIds::default().role(Some(id)),
        Ignored::Member => GuildIds::default(),
    };
    owned.ensure_in(cx, guild_id).await?;

    let mut full = false;
    app.settings
        .logging
        .update(guild_id, editor(cx).await?, |row| {
            let ids = kind.ids_mut(row);
            if ids.contains(&id) {
                return;
            }
            full = ids.len() >= LoggingSettingsRow::MAX_IGNORED;
            if !full {
                ids.push(id);
            }
        })
        .await
        .map_err(server_err)?;
    if full {
        return Err(GuildError::TooManyIgnored(LoggingSettingsRow::MAX_IGNORED));
    }
    Ok(())
}

pub async fn stop_ignoring(cx: &Cx, form: &IgnoredForm) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;

    let kind = Ignored::parse(&form.kind)?;
    let id = parse_ignored_id(&form.id)?;

    let stored = app.settings.logging.get(guild_id).await.map_err(server_err)?;
    if !kind.ids(&stored).contains(&id) {
        return Err(GuildError::NotIgnored);
    }

    app.settings
        .logging
        .update(guild_id, editor(cx).await?, |row| {
            kind.ids_mut(row).retain(|left_out| *left_out != id);
        })
        .await
        .map(|_| ())
        .map_err(server_err)
}

pub async fn send_test_entries(cx: &Cx, form: &GuildForm) -> Result<(), GuildError> {
    let (guild_id, app) = admin_app(cx, &form.guild).await?;
    let by = current_user_id(cx).await?;

    let mut tx = app.db.begin().await.map_err(server_err)?;
    let channels = test(&mut tx, guild_id, ZAYDEN_ONLY, by).await?;
    tx.commit().await.map_err(server_err)?;

    if channels == 0 {
        return Err(GuildError::NoLogChannel);
    }
    Ok(())
}
