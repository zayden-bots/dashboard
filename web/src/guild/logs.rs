use std::collections::BTreeSet;

use topcoat::context::Cx;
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
        skip_bots,
    }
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
    ];
    let skip_bots = parse_flag(&form.skip_bots);

    save_log_choices(cx, app, guild_id, &picks).await?;
    app.settings
        .logging
        .update(guild_id, editor(cx).await?, |row| row.skip_bots = skip_bots)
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
