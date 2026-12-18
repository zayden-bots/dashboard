use std::collections::HashMap;

use counting::automation::Rule;
use counting::automation_store::{self, Liveboard, PositionRole};
use counting::filter::{self, Filter};
use counting::leaderboard::{self, Board, Period, Scope};
use counting::saves::{self, GuildSaves};
use counting::sequence::Sequence;
use counting::settings::{self, Added, ChannelConfig, RulesPatch};
use counting::store::{self, ChannelRow, RunRecord};
use counting::system::NumberSystem;
use counting::{CountingError, tasks};
use topcoat::context::Cx;
use twilight_http::error::ErrorType;
use twilight_http::request::AuditLogReason;
use twilight_model::guild::Role;
use twilight_model::id::Id;
use zayden_app::applications::Slot;
use zayden_core::ELEVATED_PERMISSIONS;

mod automation;
mod filters;
pub mod history;
mod roles;

pub use self::automation::{
    AddAutomationForm,
    AddPositionRoleForm,
    LiveboardForm,
    ParsedRule,
    RemoveAutomationForm,
    RemovePositionRoleForm,
    add_counting_automation,
    add_counting_position_role,
    parse_rule,
    parse_top_n,
    remove_counting_automation,
    remove_counting_position_role,
    save_counting_liveboard,
};
pub use self::filters::{
    FilterForm,
    RemoveFilterForm,
    UnlockForm,
    add_counting_filter,
    remove_counting_filter,
    unlock_counting_channel,
};
use self::roles::check_role;
pub use self::roles::{
    TimeoutForm,
    UniqueRolesForm,
    ceiling,
    parse_timeout,
    save_counting_timeout_role,
    save_counting_unique_roles,
};
use super::error::{EngagementError, server_err};
use super::form::form_args;
use super::games::{
    ChannelForm,
    parse_channel,
    require_game_channel,
    zayden_guild,
    zayden_present,
};
use super::parse::parse_snowflake;
use crate::auth::{
    ChannelInfo,
    RoleInfo,
    admin_guild_id,
    app_state,
    db_pool,
    guild_client,
    list_guild_channels,
    list_guild_roles,
    web_state,
};
use crate::guild::dto::Tier;
use crate::guild::seat::seat;
use crate::guild::support::display_name;
use crate::guild::tier::guild_server_tier;

const COUNT_BOUND: i64 = 1_000_000_000_000;

form_args! {
    RulesForm {
        guild,
        channel_id,
        consecutive,
        cooldown,
        checkpoint,
        talking,
        ignore_bots,
        math,
        delete_wrong,
        render_math,
        topic,
        easter_eggs,
        global_listed,
    }
}

form_args! {
    GoalForm { guild, channel_id, goal }
}

form_args! {
    ModeForm { guild, channel_id, system, sequence, start, step }
}

form_args! {
    CountForm { guild, channel_id, value }
}

form_args! {
    FailRoleForm { guild, channel_id, role_id, minutes }
}

form_args! {
    BypassForm { guild, channel_id, role_id }
}

form_args! {
    WebhookForm { guild, channel_id, enabled }
}

form_args! {
    CapForm { guild, cap }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leader {
    pub name: String,
    pub counts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaders {
    pub all_time: Vec<Leader>,
    pub month: Vec<Leader>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountingPage {
    pub present: bool,
    pub pro: bool,
    pub rows: Vec<ChannelRow>,
    pub configs: Vec<ChannelConfig>,
    pub saves: GuildSaves,
    pub channels: Result<Vec<ChannelInfo>, String>,
    pub roles: Result<Vec<RoleInfo>, String>,
    pub leaders: Result<Leaders, String>,
    pub extras: HashMap<i64, ChannelExtras>,
}

static NO_EXTRAS: ChannelExtras = ChannelExtras {
    filters: Vec::new(),
    automations: Vec::new(),
    position_roles: Vec::new(),
    liveboard: None,
    runs: Vec::new(),
};

impl CountingPage {
    #[must_use]
    pub fn extras_for(&self, channel_id: i64) -> &ChannelExtras {
        self.extras.get(&channel_id).unwrap_or(&NO_EXTRAS)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChannelExtras {
    pub filters: Vec<Filter>,
    pub automations: Vec<Rule>,
    pub position_roles: Vec<PositionRole>,
    pub liveboard: Option<Liveboard>,
    pub runs: Vec<RunRecord>,
}

fn counting_error(error: CountingError) -> EngagementError {
    match error {
        CountingError::ChannelLimitFree => EngagementError::CountingChannelsFree,
        CountingError::ChannelLimit => EngagementError::CountingChannelsFull,
        CountingError::NotCountingChannel => EngagementError::ChannelNotListed,
        CountingError::InvalidConsecutive => EngagementError::CountingConsecutive,
        CountingError::InvalidCooldown => EngagementError::CountingCooldown,
        CountingError::InvalidCheckpoint => EngagementError::CountingCheckpoint,
        CountingError::InvalidStep => EngagementError::CountingStep,
        CountingError::Unrepresentable => {
            EngagementError::CountingValueUnrepresentable
        },
        CountingError::NotInSequence => EngagementError::CountingNotInSequence,
        CountingError::CountTooLarge => EngagementError::CountingTooLarge,
        CountingError::InvalidDuration => EngagementError::CountingFailRoleMinutes,
        CountingError::NeedManageRoles => EngagementError::CountingNeedManageRoles,
        CountingError::UnsafeFailRole => EngagementError::CountingUnsafeRole,
        CountingError::BypassRoleLimit => EngagementError::CountingBypassFull,
        CountingError::WebhookNeedsPro => EngagementError::CountingWebhookPro,
        CountingError::NeedManageWebhooks => {
            EngagementError::CountingWebhookPermission
        },
        CountingError::WebhookCreateFailed => EngagementError::CountingWebhookFailed,
        CountingError::InvalidCap => EngagementError::CountingSavesCap,
        CountingError::GoalBehind => EngagementError::CountingGoalBehind,
        CountingError::InvalidRule(error) => {
            EngagementError::CountingRule(error.to_string())
        },
        CountingError::InvalidFilter(error) => {
            EngagementError::CountingFilter(error.to_string())
        },
        CountingError::FilterLimit => EngagementError::CountingFiltersFull,
        CountingError::FilterExists => EngagementError::CountingFilterExists,
        CountingError::FilterNotFound => EngagementError::CountingFilterMissing,
        CountingError::RuleLimitFree => EngagementError::CountingRulesFree,
        CountingError::RuleLimit => EngagementError::CountingRulesFull,
        CountingError::RuleNotFound => EngagementError::CountingRuleMissing,
        CountingError::InvalidTimeoutRole => EngagementError::CountingTimeout,
        CountingError::LiveboardNeedsPro => EngagementError::CountingLiveboardPro,
        CountingError::PositionRolesNeedPro => EngagementError::CountingPositionPro,
        CountingError::PositionRoleLimit => EngagementError::CountingPositionFull,
        CountingError::RoleTooHigh => EngagementError::CountingRoleTooHigh,
        other @ (CountingError::Database(_)
        | CountingError::Discord(_)
        | CountingError::Json(_)
        | CountingError::GuildOnly
        | CountingError::NotManager
        | CountingError::MissingOption(_)
        | CountingError::InvalidCustomId(_)
        | CountingError::NoCountingChannels
        | CountingError::NotEnoughSaves
        | CountingError::GuildSavesFull
        | CountingError::MathRender(_)
        | CountingError::Graphics(_)
        | CountingError::RuleMissing(_)
        | CountingError::NotifyLimit
        | CountingError::NotifyChannelFull
        | CountingError::NotifyBehind
        | CountingError::NotifyTooFrequent
        | CountingError::NotifyDuplicate
        | CountingError::NotifyNotFound
        | CountingError::NeedManagePermissions
        | CountingError::LiveboardNoAccess
        | CountingError::EconomyOff
        | CountingError::NotEnoughCoins(_)
        | CountingError::SaveBoughtToday
        | CountingError::PersonalSavesFull) => server_err(other),
    }
}

fn mode_error(error: CountingError) -> EngagementError {
    if matches!(error, CountingError::Unrepresentable) {
        EngagementError::CountingModeUnrepresentable
    } else {
        counting_error(error)
    }
}

fn whole(raw: &str, error: EngagementError) -> Result<i64, EngagementError> {
    raw.trim().parse::<i64>().map_err(|_e| error)
}

fn bounded(raw: &str, field: &'static str) -> Result<i64, EngagementError> {
    whole(raw, EngagementError::CountingNumber(field))
        .ok()
        .filter(|value| (-COUNT_BOUND..=COUNT_BOUND).contains(value))
        .ok_or(EngagementError::CountingNumber(field))
}

fn bounded_or(
    raw: &str,
    field: &'static str,
    empty: i64,
) -> Result<i64, EngagementError> {
    if raw.trim().is_empty() { Ok(empty) } else { bounded(raw, field) }
}

pub(super) fn flag(raw: &str) -> Result<bool, EngagementError> {
    match raw {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(EngagementError::Invalid("toggle")),
    }
}

const fn status_of(error: &twilight_http::Error) -> Option<u16> {
    if let ErrorType::Response { status, .. } = error.kind() {
        Some(status.get())
    } else {
        None
    }
}

async fn is_pro(cx: &Cx, guild_id: i64) -> bool {
    matches!(
        guild_server_tier(cx, guild_id.cast_unsigned()).await,
        Ok(Tier::Pro | Tier::Ultra)
    )
}

async fn leader_rows(
    cx: &Cx,
    guild_id: i64,
    period: Period,
) -> Result<Vec<(i64, i64)>, EngagementError> {
    let page = leaderboard::page(
        db_pool(cx)?,
        Board::Users,
        Scope { guild_id, channel_id: None },
        period,
        1,
    )
    .await
    .map_err(counting_error)?;

    Ok(page.rows.into_iter().map(|row| (row.id, row.value)).collect())
}

fn named(rows: &[(i64, i64)], names: &HashMap<i64, String>) -> Vec<Leader> {
    rows.iter()
        .map(|(id, counts)| Leader {
            name: names.get(id).cloned().unwrap_or_default(),
            counts: *counts,
        })
        .collect()
}

async fn load_leaders(cx: &Cx, guild_id: i64) -> Result<Leaders, EngagementError> {
    let all_time = leader_rows(cx, guild_id, Period::All).await?;
    let month = leader_rows(cx, guild_id, Period::Month).await?;

    let discord = &web_state(cx)?.discord;
    let http = guild_client(cx, guild_id).await?;
    let mut names = HashMap::new();
    for (id, _) in all_time.iter().chain(&month) {
        if !names.contains_key(id) {
            let name = display_name(
                discord,
                &http,
                guild_id.cast_unsigned(),
                id.cast_unsigned(),
            )
            .await;
            names.insert(*id, name);
        }
    }

    Ok(Leaders { all_time: named(&all_time, &names), month: named(&month, &names) })
}

pub async fn load_counting_page(
    cx: &Cx,
    guild: &str,
) -> Result<CountingPage, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;

    if !zayden_present(cx, guild_id).await? {
        return Ok(CountingPage {
            present: false,
            pro: false,
            rows: Vec::new(),
            configs: Vec::new(),
            saves: GuildSaves { quarters: 0, cap: 2 },
            channels: Ok(Vec::new()),
            roles: Ok(Vec::new()),
            leaders: Ok(Leaders { all_time: Vec::new(), month: Vec::new() }),
            extras: HashMap::new(),
        });
    }

    let pool = db_pool(cx)?;
    let rows =
        store::guild_channels(pool, guild_id).await.map_err(counting_error)?;
    let configs = settings::list(pool, guild_id).await.map_err(counting_error)?;
    let saves = saves::guild(pool, guild_id).await.map_err(counting_error)?;
    let pro = is_pro(cx, guild_id).await;
    let channels = list_guild_channels(cx, guild).await.map_err(|e| e.to_string());
    let roles = list_guild_roles(cx, guild).await.map_err(|e| e.to_string());
    let leaders = load_leaders(cx, guild_id).await.map_err(|e| e.to_string());

    let mut extras = HashMap::new();
    for config in &configs {
        let channel_id = config.channel_id;
        extras.insert(channel_id, ChannelExtras {
            filters: filter::list(pool, guild_id, channel_id)
                .await
                .map_err(counting_error)?,
            automations: automation_store::list_rules(pool, guild_id, channel_id)
                .await
                .map_err(counting_error)?,
            position_roles: automation_store::list_position_roles(
                pool, guild_id, channel_id,
            )
            .await
            .map_err(counting_error)?,
            liveboard: automation_store::liveboard(pool, channel_id)
                .await
                .map_err(counting_error)?,
            runs: store::recent_runs(pool, guild_id, channel_id, 50)
                .await
                .map_err(counting_error)?,
        });
    }

    Ok(CountingPage {
        present: true,
        pro,
        rows,
        configs,
        saves,
        channels,
        roles,
        leaders,
        extras,
    })
}

async fn application_id(cx: &Cx, guild_id: i64) -> Result<i64, EngagementError> {
    Ok(seat(app_state(cx)?, guild_id, Slot::Zayden).await?.application_id)
}

pub async fn add_counting_channel(
    cx: &Cx,
    form: &ChannelForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let pool = db_pool(cx)?;

    let channel = parse_channel(&form.channel_id)?;
    require_game_channel(cx, &form.guild, channel).await?;

    let pro = is_pro(cx, guild_id).await;
    match settings::add_channel(pool, guild_id, channel, pro)
        .await
        .map_err(counting_error)?
    {
        Added::AlreadyOn => Err(EngagementError::ChannelAlreadyListed),
        Added::New | Added::Reenabled => Ok(()),
    }
}

pub async fn remove_counting_channel(
    cx: &Cx,
    form: &ChannelForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let pool = db_pool(cx)?;

    let channel = parse_channel(&form.channel_id)?;

    if !settings::remove_channel(pool, guild_id, channel)
        .await
        .map_err(counting_error)?
    {
        return Err(EngagementError::ChannelNotListed);
    }

    if let Some(old) =
        settings::take_webhook(pool, channel).await.map_err(counting_error)?
    {
        let http = guild_client(cx, guild_id).await?;
        delete_webhook(
            &http,
            old.id,
            Some(old.token.expose_secret()),
            "Counting turned off",
        )
        .await;
    }

    Ok(())
}

pub async fn save_counting_rules(
    cx: &Cx,
    form: &RulesForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    let topic = flag(&form.topic)?;
    let was_topic = settings::load(pool, channel)
        .await
        .map_err(counting_error)?
        .is_some_and(|config| config.topic);

    let patch = RulesPatch {
        consecutive: Some(whole(
            &form.consecutive,
            EngagementError::CountingConsecutive,
        )?),
        talking: Some(flag(&form.talking)?),
        ignore_bots: Some(flag(&form.ignore_bots)?),
        math: Some(flag(&form.math)?),
        delete_wrong: Some(flag(&form.delete_wrong)?),
        cooldown_secs: Some(whole(
            &form.cooldown,
            EngagementError::CountingCooldown,
        )?),
        checkpoint_every: Some(whole(
            &form.checkpoint,
            EngagementError::CountingCheckpoint,
        )?),
        render_math: Some(flag(&form.render_math)?),
        topic: Some(topic),
        easter_eggs: Some(flag(&form.easter_eggs)?),
        global_listed: Some(flag(&form.global_listed)?),
    };

    settings::update_rules(pool, guild_id, channel, patch)
        .await
        .map_err(counting_error)?;

    if topic && !was_topic {
        ensure_topic(cx, pool, guild_id, channel).await?;
    }

    Ok(())
}

async fn ensure_topic(
    cx: &Cx,
    pool: &sqlx::PgPool,
    guild_id: i64,
    channel: i64,
) -> Result<(), EngagementError> {
    let application = application_id(cx, guild_id).await?;
    tasks::ensure_topic_now(
        pool,
        application,
        guild_id.cast_unsigned(),
        channel.cast_unsigned(),
    )
    .await
    .map_err(counting_error)
}

pub async fn save_counting_goal(
    cx: &Cx,
    form: &GoalForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    let goal = parse_goal(&form.goal)?;
    let config = settings::set_goal(pool, guild_id, channel, goal)
        .await
        .map_err(counting_error)?;

    if config.topic {
        ensure_topic(cx, pool, guild_id, channel).await?;
    }

    Ok(())
}

pub fn parse_goal(raw: &str) -> Result<Option<i64>, EngagementError> {
    if raw.trim().is_empty() {
        return Ok(None);
    }

    whole(raw, EngagementError::CountingGoal)
        .ok()
        .filter(|goal| *goal >= 1)
        .map(Some)
        .ok_or(EngagementError::CountingGoal)
}

pub async fn save_counting_mode(
    cx: &Cx,
    form: &ModeForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    let system = NumberSystem::from_db(form.system.trim())
        .ok_or(EngagementError::Invalid("number system"))?;
    let start = bounded_or(&form.start, "start", 1)?;
    let step = bounded_or(&form.step, "step", 1)?;
    let sequence = Sequence::from_db(form.sequence.trim(), start, step)
        .ok_or(EngagementError::Invalid("sequence"))?;

    let row = store::channel(pool, channel)
        .await
        .map_err(counting_error)?
        .filter(|row| row.enabled && row.guild_id == guild_id)
        .ok_or(EngagementError::ChannelNotListed)?;
    if row.system == system && row.rules.sequence == sequence {
        return Ok(());
    }

    store::set_mode(pool, guild_id, channel, Some(system), Some(sequence))
        .await
        .map_err(mode_error)?;

    Ok(())
}

pub async fn set_counting_count(
    cx: &Cx,
    form: &CountForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    let value = if form.value.trim().is_empty() {
        None
    } else {
        Some(bounded(&form.value, "value")?)
    };

    store::set_count(pool, guild_id, channel, value)
        .await
        .map_err(counting_error)?;

    Ok(())
}

pub(super) fn find_role_in(
    roles: &[Role],
    role: u64,
) -> Result<&Role, EngagementError> {
    roles
        .iter()
        .find(|found| found.id.get() == role)
        .ok_or(EngagementError::CountingUnknownRole)
}

pub(super) async fn find_role(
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

// mirrors `zayden_core::is_safe_role` (which takes serenity types)
pub(super) const fn safe_role(guild_id: i64, role: &Role) -> bool {
    role.id.get() != guild_id.cast_unsigned()
        && !role.managed
        && role.permissions.bits() & ELEVATED_PERMISSIONS.bits() == 0
}

pub async fn save_counting_fail_role(
    cx: &Cx,
    form: &FailRoleForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    let (role_id, minutes) = if form.role_id.trim().is_empty() {
        (None, 0)
    } else {
        let minutes = if form.minutes.trim().is_empty() {
            0
        } else {
            whole(&form.minutes, EngagementError::CountingFailRoleMinutes)?
        };
        let role = parse_snowflake("role id", &form.role_id)?;
        check_role(cx, &form.guild, guild_id, role).await?;
        (Some(role.cast_signed()), minutes)
    };

    settings::set_fail_role(pool, guild_id, channel, role_id, minutes)
        .await
        .map_err(counting_error)?;

    Ok(())
}

pub async fn add_counting_bypass(
    cx: &Cx,
    form: &BypassForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    let role = parse_snowflake("role id", &form.role_id)?;
    find_role(cx, guild_id, role).await?;

    settings::add_bypass_role(pool, guild_id, channel, role.cast_signed())
        .await
        .map_err(counting_error)?;

    Ok(())
}

pub async fn remove_counting_bypass(
    cx: &Cx,
    form: &BypassForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    let role = parse_snowflake("role id", &form.role_id)?;

    settings::remove_bypass_role(pool, guild_id, channel, role.cast_signed())
        .await
        .map_err(counting_error)?;

    Ok(())
}

async fn delete_webhook(
    http: &twilight_http::Client,
    id: i64,
    token: Option<&str>,
    reason: &str,
) {
    let Some(id) = Id::new_checked(id.cast_unsigned()) else {
        return;
    };
    let mut request = http.delete_webhook(id);
    if let Some(token) = token {
        request = request.token(token);
    }
    if let Err(error) = request.reason(reason).await {
        tracing::debug!(status = ?status_of(&error), "counting webhook delete failed");
    }
}

pub async fn save_counting_webhook(
    cx: &Cx,
    form: &WebhookForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    let enabled = flag(&form.enabled)?;
    let http = guild_client(cx, guild_id).await?;

    if !enabled {
        let (_config, old) = settings::disable_webhook(pool, guild_id, channel)
            .await
            .map_err(counting_error)?;
        if let Some(old) = old {
            delete_webhook(
                &http,
                old.id,
                Some(old.token.expose_secret()),
                "Counting webhook reposts off",
            )
            .await;
        }
        return Ok(());
    }

    if !is_pro(cx, guild_id).await {
        return Err(EngagementError::CountingWebhookPro);
    }
    if settings::stored_webhook(pool, guild_id, channel)
        .await
        .map_err(counting_error)?
        .is_some()
    {
        settings::enable_webhook(pool, guild_id, channel, None)
            .await
            .map_err(counting_error)?;
        return Ok(());
    }

    let channel_ref = Id::new_checked(channel.cast_unsigned())
        .ok_or(EngagementError::TextChannel)?;
    let created = http
        .create_webhook(channel_ref, "Zayden Counting")
        .reason("Counting webhook reposts")
        .await
        .map_err(|error| {
            let status = status_of(&error);
            tracing::debug!(?status, "counting webhook create failed");
            if status == Some(403) {
                EngagementError::CountingWebhookPermission
            } else {
                EngagementError::CountingWebhookFailed
            }
        })?;
    let webhook = created.model().await.map_err(|error| {
        tracing::debug!(%error, "counting webhook create reply unreadable");
        EngagementError::CountingWebhookFailed
    })?;

    let id = webhook.id.get().cast_signed();
    let Some(token) = webhook.token.filter(|token| (1..=256).contains(&token.len()))
    else {
        delete_webhook(&http, id, None, "Counting webhook without a token").await;
        return Err(EngagementError::CountingWebhookFailed);
    };

    let (_config, inserted) =
        match settings::enable_webhook(pool, guild_id, channel, Some((id, &token)))
            .await
        {
            Ok(saved) => saved,
            Err(error) => {
                delete_webhook(
                    &http,
                    id,
                    Some(&token),
                    "Counting webhook not saved",
                )
                .await;
                return Err(counting_error(error));
            },
        };
    if !inserted {
        delete_webhook(&http, id, Some(&token), "Duplicate counting webhook").await;
    }

    Ok(())
}

pub async fn save_counting_cap(
    cx: &Cx,
    form: &CapForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let pool = db_pool(cx)?;

    let cap = whole(&form.cap, EngagementError::CountingSavesCap)?;

    saves::set_cap(pool, guild_id, cap).await.map_err(counting_error)?;

    Ok(())
}
