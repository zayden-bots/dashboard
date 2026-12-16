use counting::automation::{
    self,
    Action,
    FREE_RULES,
    MAX_RULE_N,
    MAX_SET_COUNT,
    PRO_RULES,
    Trigger,
};
use counting::pattern::Pattern;
use counting::{automation_store, engine, settings, tasks};
use topcoat::context::Cx;
use twilight_model::id::Id;

use super::roles::check_role;
use super::{application_id, counting_error, is_pro, whole};
use crate::auth::{
    AuthError,
    db_pool,
    ensure_bot_can_post,
    guild_client,
    web_state,
};
use crate::engagement::error::EngagementError;
use crate::engagement::form::form_args;
use crate::engagement::games::{parse_channel, require_game_channel, zayden_guild};
use crate::engagement::parse::parse_snowflake;

form_args! {
    AddAutomationForm {
        guild,
        channel_id,
        trigger,
        n,
        action,
        role_id,
        content,
        pattern,
        target,
    }
}

form_args! {
    RemoveAutomationForm { guild, channel_id, rule_id }
}

form_args! {
    AddPositionRoleForm { guild, channel_id, role_id, top_n }
}

form_args! {
    RemovePositionRoleForm { guild, channel_id, role_id }
}

form_args! {
    LiveboardForm { guild, channel_id, target_channel_id }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedRule {
    pub trigger: Trigger,
    pub action: Action,
    pub role: Option<u64>,
}

pub fn parse_rule(
    trigger: &str,
    n: &str,
    action: &str,
    role_id: &str,
    content: &str,
    pattern: &str,
    target: &str,
) -> Result<ParsedRule, EngagementError> {
    let kind = trigger.trim();
    let n = if matches!(kind, "fail" | "regex") {
        0
    } else {
        whole(n, EngagementError::CountingRuleN)
            .ok()
            .filter(|n| (1..=MAX_RULE_N).contains(n))
            .ok_or(EngagementError::CountingRuleN)?
    };
    let pattern = if kind == "regex" {
        Pattern::new(pattern).map_err(|error| {
            EngagementError::CountingRulePattern(error.to_string())
        })?;
        Some(pattern)
    } else {
        None
    };
    let trigger = Trigger::from_db(kind, n, pattern)
        .ok_or(EngagementError::Invalid("trigger"))?;

    let action_kind = action.trim();
    let role = match action_kind {
        "add_role" | "remove_role" | "unique_role" => {
            if role_id.trim().is_empty() {
                return Err(EngagementError::CountingRuleNeedsRole);
            }
            Some(parse_snowflake("role id", role_id)?)
        },
        _ => None,
    };
    let text = match action_kind {
        "message" | "react" => {
            let text = content.trim();
            if text.is_empty() {
                return Err(EngagementError::CountingRuleNeedsText);
            }
            Some(text.to_owned())
        },
        _ => None,
    };
    let value = if action_kind == "set_count" {
        Some(
            whole(target, EngagementError::CountingRuleTarget)
                .ok()
                .filter(|value| (0..=MAX_SET_COUNT).contains(value))
                .ok_or(EngagementError::CountingRuleTarget)?,
        )
    } else {
        None
    };
    let action =
        Action::from_db(action_kind, role.map(u64::cast_signed), text, value)
            .ok_or(EngagementError::Invalid("action"))?;

    automation::validate(&trigger, &action)
        .map_err(|error| EngagementError::CountingRule(error.to_string()))?;

    Ok(ParsedRule { trigger, action, role })
}

pub async fn add_counting_automation(
    cx: &Cx,
    form: &AddAutomationForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    let parsed = parse_rule(
        &form.trigger,
        &form.n,
        &form.action,
        &form.role_id,
        &form.content,
        &form.pattern,
        &form.target,
    )?;
    if let Some(role) = parsed.role {
        check_role(cx, &form.guild, guild_id, role).await?;
    }
    if let Action::SetCount(value) = parsed.action {
        let config = settings::load(pool, channel)
            .await
            .map_err(counting_error)?
            .filter(|config| config.guild_id == guild_id)
            .ok_or(EngagementError::ChannelNotListed)?;
        engine::set_count_target(config.system, config.sequence, value)
            .map_err(counting_error)?;
    }

    let limit = if is_pro(cx, guild_id).await { PRO_RULES } else { FREE_RULES };
    automation_store::add_rule(
        pool,
        guild_id,
        channel,
        &parsed.trigger,
        &parsed.action,
        limit,
    )
    .await
    .map_err(counting_error)?;

    Ok(())
}

pub async fn remove_counting_automation(
    cx: &Cx,
    form: &RemoveAutomationForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    let rule = whole(&form.rule_id, EngagementError::CountingRuleMissing)?;
    if !automation_store::remove_rule(pool, guild_id, channel, rule)
        .await
        .map_err(counting_error)?
    {
        return Err(EngagementError::CountingRuleMissing);
    }

    Ok(())
}

pub fn parse_top_n(raw: &str) -> Result<i16, EngagementError> {
    whole(raw, EngagementError::CountingTopN)
        .ok()
        .filter(|top| (1..=25).contains(top))
        .and_then(|top| i16::try_from(top).ok())
        .ok_or(EngagementError::CountingTopN)
}

pub async fn add_counting_position_role(
    cx: &Cx,
    form: &AddPositionRoleForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    if !is_pro(cx, guild_id).await {
        return Err(EngagementError::CountingPositionPro);
    }
    let top_n = parse_top_n(&form.top_n)?;
    let role = parse_snowflake("role id", &form.role_id)?;
    check_role(cx, &form.guild, guild_id, role).await?;

    automation_store::add_position_role(
        pool,
        guild_id,
        channel,
        role.cast_signed(),
        top_n,
    )
    .await
    .map_err(counting_error)?;

    let application = application_id(cx, guild_id).await?;
    tasks::ensure_sync_now(
        pool,
        application,
        guild_id.cast_unsigned(),
        channel.cast_unsigned(),
    )
    .await
    .map_err(counting_error)?;

    Ok(())
}

pub async fn remove_counting_position_role(
    cx: &Cx,
    form: &RemovePositionRoleForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;

    let role = parse_snowflake("role id", &form.role_id)?;
    if !automation_store::remove_position_role(
        pool,
        guild_id,
        channel,
        role.cast_signed(),
    )
    .await
    .map_err(counting_error)?
    {
        return Err(EngagementError::CountingRoleMissing);
    }

    Ok(())
}

async fn delete_board_message(
    cx: &Cx,
    application: i64,
    guild_id: i64,
    target_channel_id: i64,
    message_id: i64,
) {
    let (Some(channel), Some(message)) = (
        Id::new_checked(target_channel_id.cast_unsigned()),
        Id::new_checked(message_id.cast_unsigned()),
    ) else {
        return;
    };
    let http = match web_state(cx) {
        Ok(state) => match state.app_client(application).await {
            Some(http) => http,
            None => match guild_client(cx, guild_id).await {
                Ok(http) => http,
                Err(_) => return,
            },
        },
        Err(_) => return,
    };
    if let Err(error) = http.delete_message(channel, message).await {
        tracing::debug!(%error, "counting liveboard message delete failed");
    }
}

pub async fn save_counting_liveboard(
    cx: &Cx,
    form: &LiveboardForm,
) -> Result<(), EngagementError> {
    let guild_id = zayden_guild(cx, &form.guild).await?;
    let channel = parse_channel(&form.channel_id)?;
    let pool = db_pool(cx)?;
    let application = application_id(cx, guild_id).await?;

    if form.target_channel_id.trim().is_empty() {
        if let Some(old) =
            automation_store::delete_liveboard(pool, guild_id, channel)
                .await
                .map_err(counting_error)?
            && let Some(message) = old.message_id
        {
            delete_board_message(
                cx,
                application,
                guild_id,
                old.target_channel_id,
                message,
            )
            .await;
        }
        return Ok(());
    }

    if !is_pro(cx, guild_id).await {
        return Err(EngagementError::CountingLiveboardPro);
    }
    let target = parse_channel(&form.target_channel_id)?;
    require_game_channel(cx, &form.guild, target).await?;
    match ensure_bot_can_post(cx, guild_id, target, application).await {
        Ok(()) => {},
        Err(AuthError::BotCannotPost { .. }) => {
            return Err(EngagementError::CountingLiveboardAccess);
        },
        Err(other) => return Err(other.into()),
    }

    let old = automation_store::upsert_liveboard(pool, guild_id, channel, target)
        .await
        .map_err(counting_error)?;
    if let Some(old) = old
        && old.target_channel_id != target
        && let Some(message) = old.message_id
    {
        delete_board_message(
            cx,
            application,
            guild_id,
            old.target_channel_id,
            message,
        )
        .await;
    }

    tasks::ensure_sync_now(
        pool,
        application,
        guild_id.cast_unsigned(),
        channel.cast_unsigned(),
    )
    .await
    .map_err(counting_error)?;

    Ok(())
}
