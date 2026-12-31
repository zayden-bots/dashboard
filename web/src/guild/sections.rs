use std::collections::BTreeSet;

use deadlock::db::announce::PatchAnnounceRow;
use deadlock::db::{squad_channel, summary_channel};
use futures_util::future::join_all;
use sqlx::PgPool;
use topcoat::context::Cx;
use twilight_http::Client;
use zayden_app::config::LoggingSettingsRow;
use zayden_app::mod_log::{Channels, Source};
use zayden_app::state::AppState as ZaydenAppState;

use super::access::admin_app;
use super::dto::{
    AiSection,
    DeadlockSection,
    FamilySection,
    FaqSection,
    GeneralSection,
    HoneypotSection,
    IgnoredRow,
    LfgSection,
    LogsSection,
    MarketplaceSection,
    ModerationSection,
    MusicSection,
    SectionSettings,
    SuggestionsSection,
    SupportRolesSection,
    SupportSection,
    TempVoiceSection,
    TicketsSection,
};
use super::error::{GuildError, server_err};
use super::logs::{Ignored, channel_problems, choice_value, ignored_ids};
use super::parse::opt_str;
use super::patreon::fetch_patreon_status;
use super::support::{display_name, fetch_helper_links, fetch_support_roles};
use super::youtube::fetch_youtube_status;
use crate::auth::{LogCheck, db_pool, guild_client, web_state};
use crate::state::DiscordState;
use crate::util::server_error_text;

async fn general_section(
    app: &ZaydenAppState,
    guild_id: i64,
) -> Result<GeneralSection, GuildError> {
    let (channels, roles) = tokio::join!(
        app.settings.channels.get(guild_id),
        app.settings.roles.get(guild_id),
    );
    let channels = channels.map_err(server_err)?;
    let roles = roles.map_err(server_err)?;

    Ok(GeneralSection {
        rules_channel_id: opt_str(channels.rules_channel_id),
        general_channel_id: opt_str(channels.general_channel_id),
        spoiler_channel_id: opt_str(channels.spoiler_channel_id),
        artist_role_id: opt_str(roles.artist_role_id),
        sleep_role_id: opt_str(roles.sleep_role_id),
        verified_role_id: opt_str(roles.verified_role_id),
    })
}

async fn ai_section(
    app: &ZaydenAppState,
    guild_id: i64,
) -> Result<AiSection, GuildError> {
    let ai = app.settings.ai.get(guild_id).await.map_err(server_err)?;

    Ok(AiSection { enabled: ai.enabled, channel_id: opt_str(ai.channel_id) })
}

async fn family_section(
    app: &ZaydenAppState,
    guild_id: i64,
) -> Result<FamilySection, GuildError> {
    let family = app.settings.family.get(guild_id).await.map_err(server_err)?;

    Ok(FamilySection { max_partners: family.max_partners.to_string() })
}

async fn honeypot_section(
    app: &ZaydenAppState,
    guild_id: i64,
) -> Result<HoneypotSection, GuildError> {
    let honeypot = app.settings.honeypot.get(guild_id).await.map_err(server_err)?;

    Ok(HoneypotSection {
        channel_id: opt_str(honeypot.channel_id),
        exempt_admins: honeypot.exempt_admins,
        exempt_role_id: opt_str(honeypot.exempt_role_id),
        purge_seconds: honeypot.purge_seconds.to_string(),
        points: honeypot.points.to_string(),
    })
}

async fn moderation_section(
    app: &ZaydenAppState,
    guild_id: i64,
) -> Result<ModerationSection, GuildError> {
    let moderation =
        app.settings.moderation.get(guild_id).await.map_err(server_err)?;

    Ok(ModerationSection { reset_lifted_bans: moderation.reset_lifted_bans })
}

async fn lfg_section(
    app: &ZaydenAppState,
    guild_id: i64,
) -> Result<LfgSection, GuildError> {
    let lfg = app.settings.lfg.get(guild_id).await.map_err(server_err)?;

    Ok(LfgSection {
        channel_id: opt_str(lfg.lfg_channel_id),
        role_id: opt_str(lfg.lfg_role_id),
        scheduled_thread_id: opt_str(lfg.lfg_scheduled_thread_id),
    })
}

async fn ignored_rows(
    cx: &Cx,
    guild_id: i64,
    logging: &LoggingSettingsRow,
) -> Vec<IgnoredRow> {
    let lookup = match (web_state(cx), guild_client(cx, guild_id).await) {
        (Ok(state), Ok(http)) => Some((&state.discord, http)),
        _ => None,
    };
    let lookup = lookup.as_ref();

    join_all(ignored_ids(logging).map(async |(kind, id)| {
        let name = match lookup {
            Some((discord, http)) if kind == Ignored::Member => Some(
                display_name(
                    discord,
                    http,
                    guild_id.cast_unsigned(),
                    id.cast_unsigned(),
                )
                .await,
            ),
            _ => None,
        };
        IgnoredRow { kind, id: id.to_string(), name }
    }))
    .await
}

async fn logs_section(
    cx: &Cx,
    app: &ZaydenAppState,
    guild_id: i64,
) -> Result<LogsSection, GuildError> {
    let choices = Channels::load(&app.db, guild_id).await.map_err(server_err)?;
    let used: BTreeSet<i64> = Source::EACH
        .into_iter()
        .filter_map(|source| choices.channel(source))
        .collect();
    let used: Vec<i64> = used.into_iter().collect();
    let check =
        channel_problems(cx, app, guild_id, &used).await.unwrap_or_else(|error| {
            tracing::warn!(guild_id, %error, "cannot check the log channels");
            LogCheck::default()
        });
    let reads_audit_log =
        [Source::Server, Source::Members, Source::Voice, Source::Messages]
            .into_iter()
            .any(|source| choices.channel(source).is_some());
    let logging = app.settings.logging.get(guild_id).await.map_err(server_err)?;

    Ok(LogsSection {
        choices,
        problems: check.problems,
        audit_log_hidden: check.audit_log_hidden && reads_audit_log,
        skip_bots: logging.skip_bots,
        young_account_days: logging.young_account_days.to_string(),
        ignored: ignored_rows(cx, guild_id, &logging).await,
    })
}

async fn marketplace_section(
    app: &ZaydenAppState,
    guild_id: i64,
) -> Result<MarketplaceSection, GuildError> {
    let (market, logs) = tokio::join!(
        app.settings.market.get(guild_id),
        Channels::load(&app.db, guild_id),
    );
    let market = market.map_err(server_err)?;
    let logs = logs.map_err(server_err)?;

    Ok(MarketplaceSection {
        forum_id: opt_str(market.forum_id),
        trader_role_id: opt_str(market.trader_role_id),
        log_channel_id: choice_value(logs.choice(Source::Marketplace)),
        report_channel_id: choice_value(logs.choice(Source::MarketplaceReports)),
        report_role_id: opt_str(market.report_role_id),
        min_member_days: market.min_member_days.to_string(),
        daily_posts: market.daily_posts.to_string(),
        trial_mode: market.trial_mode,
        tags: market
            .tags
            .iter()
            .map(|(key, id)| (key.clone(), id.to_string()))
            .collect(),
    })
}

async fn music_section(
    app: &ZaydenAppState,
    guild_id: i64,
) -> Result<MusicSection, GuildError> {
    let music = app.settings.music.get(guild_id).await.map_err(server_err)?;

    Ok(MusicSection {
        dj_role_id: opt_str(music.dj_role_id),
        auto_disconnect_secs: music.auto_disconnect_secs.to_string(),
        announce_now_playing: music.announce_now_playing,
        announce_channel_id: opt_str(music.announce_channel_id),
    })
}

async fn deadlock_section(
    app: &ZaydenAppState,
    guild_id: i64,
) -> Result<DeadlockSection, GuildError> {
    let announce =
        PatchAnnounceRow::select(&app.db, guild_id).await.map_err(server_err)?;
    let summary_channel_id =
        summary_channel::select(&app.db, guild_id).await.map_err(server_err)?;
    let squad =
        squad_channel::select(&app.db, guild_id).await.map_err(server_err)?;

    Ok(DeadlockSection {
        channel_id: announce.as_ref().map(|a| a.channel_id.to_string()),
        message: announce.as_ref().and_then(|a| a.message.clone()),
        ping_role_ids: announce
            .iter()
            .flat_map(|a| &a.ping_role_ids)
            .map(ToString::to_string)
            .collect(),
        include_news: announce.as_ref().is_some_and(|a| a.include_news),
        summary_channel_id: opt_str(summary_channel_id),
        squad_channel_id: opt_str(squad.map(|row| row.channel_id)),
    })
}

async fn temp_voice_section(
    app: &ZaydenAppState,
    guild_id: i64,
) -> Result<TempVoiceSection, GuildError> {
    let temp_voice =
        app.settings.temp_voice.get(guild_id).await.map_err(server_err)?;

    Ok(TempVoiceSection {
        category: opt_str(temp_voice.temp_voice_category),
        creator_channel: opt_str(temp_voice.temp_voice_creator_channel),
        persistent_role_ids: temp_voice
            .persistent_role_ids
            .iter()
            .map(ToString::to_string)
            .collect(),
    })
}

async fn tickets_section(
    app: &ZaydenAppState,
    guild_id: i64,
) -> Result<TicketsSection, GuildError> {
    let support = app.settings.support.get(guild_id).await.map_err(server_err)?;

    Ok(TicketsSection {
        support_channel_id: opt_str(support.support_channel_id),
        solved_tag_id: opt_str(support.solved_tag_id),
        closed_tag_id: opt_str(support.closed_tag_id),
        solved_archive_secs: support.solved_archive_secs.to_string(),
        idle_enabled: support.idle_enabled,
        idle_after_secs: support.idle_after_secs.to_string(),
        idle_close_enabled: support.idle_close_enabled,
        idle_close_after_secs: support.idle_close_after_secs.to_string(),
        stale_enabled: support.stale_enabled,
        stale_tag_id: opt_str(support.stale_tag_id),
        stale_after_secs: support.stale_after_secs.to_string(),
    })
}

async fn suggestions_section(
    app: &ZaydenAppState,
    guild_id: i64,
) -> Result<SuggestionsSection, GuildError> {
    let suggestions =
        app.settings.suggestions.get(guild_id).await.map_err(server_err)?;

    Ok(SuggestionsSection {
        suggestions_channel_id: opt_str(suggestions.suggestions_channel_id),
        review_channel_id: opt_str(suggestions.review_channel_id),
        promote_threshold: suggestions.promote_threshold.to_string(),
        demote_threshold: suggestions.demote_threshold.to_string(),
    })
}

async fn wiki_section(
    app: &ZaydenAppState,
    guild_id: i64,
) -> Result<FaqSection, GuildError> {
    let faq = app.settings.faq.get(guild_id).await.map_err(server_err)?;

    Ok(FaqSection {
        enabled: faq.enabled,
        auto_triage: faq.auto_triage,
        auto_generate: faq.auto_generate,
        wiki_url: faq.wiki_url.clone().unwrap_or_default(),
        wiki_api_key_set: faq
            .wiki_api_key
            .as_deref()
            .is_some_and(|key| !key.trim().is_empty()),
        wiki_locale: faq.wiki_locale.clone(),
        max_results: faq.max_results.to_string(),
        answer_max_tokens: faq.answer_max_tokens.to_string(),
        answer_temperature: faq.answer_temperature.to_string(),
    })
}

async fn support_roles_section(
    pool: &PgPool,
    discord: &DiscordState,
    http: &Client,
    guild_id: i64,
) -> SupportRolesSection {
    let (support_roles, helper_links) = tokio::join!(
        fetch_support_roles(pool, guild_id),
        fetch_helper_links(pool, discord, http, guild_id),
    );

    SupportRolesSection {
        support_roles: support_roles.map_err(server_error_text),
        helper_links: helper_links.map_err(server_error_text),
    }
}

pub async fn get_section_settings(
    cx: &Cx,
    guild: &str,
    section: &str,
) -> Result<SectionSettings, GuildError> {
    let (guild_id, app) = admin_app(cx, guild).await?;

    Ok(match section {
        "ai" => SectionSettings::Ai(ai_section(app, guild_id).await?),
        "deadlock" => {
            SectionSettings::Deadlock(deadlock_section(app, guild_id).await?)
        },
        "family" => SectionSettings::Family(family_section(app, guild_id).await?),
        "honeypot" => {
            SectionSettings::Honeypot(honeypot_section(app, guild_id).await?)
        },
        "lfg" => SectionSettings::Lfg(lfg_section(app, guild_id).await?),
        "logs" => SectionSettings::Logs(logs_section(cx, app, guild_id).await?),
        "marketplace" => {
            SectionSettings::Marketplace(marketplace_section(app, guild_id).await?)
        },
        "moderation" => {
            SectionSettings::Moderation(moderation_section(app, guild_id).await?)
        },
        "music" => SectionSettings::Music(music_section(app, guild_id).await?),
        "temp-voice" => {
            SectionSettings::TempVoice(temp_voice_section(app, guild_id).await?)
        },
        "patreon" => SectionSettings::Patreon(
            fetch_patreon_status(app, guild_id).await.map_err(server_error_text),
        ),
        "youtube" => SectionSettings::Youtube(
            fetch_youtube_status(app, guild_id).await.map_err(server_error_text),
        ),
        "support" => {
            support(SupportSection::Tickets(tickets_section(app, guild_id).await?))
        },
        "support-suggestions" => support(SupportSection::Suggestions(
            suggestions_section(app, guild_id).await?,
        )),
        "support-wiki" => {
            support(SupportSection::Wiki(wiki_section(app, guild_id).await?))
        },
        "support-roles" => {
            let pool = db_pool(cx)?;
            let discord = &web_state(cx)?.discord;
            let http = guild_client(cx, guild_id).await?;
            support(SupportSection::Roles(
                support_roles_section(pool, discord, &http, guild_id).await,
            ))
        },
        _ => SectionSettings::General(general_section(app, guild_id).await?),
    })
}

fn support(section: SupportSection) -> SectionSettings {
    SectionSettings::Support(Box::new(section))
}
