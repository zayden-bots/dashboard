use counting::engine::expected;
use counting::global::GlobalStatus;
use counting::sequence::Sequence;
use counting::settings::{ChannelConfig, MAX_BYPASS_ROLES};
use counting::system::NumberSystem;
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, component, view};

use super::automation::{automations, liveboard_form, position_roles};
use super::filters::message_filters;
use super::goal::goal_form;
use super::history::history;
use super::roles::{timeout_form, unique_roles_form};
use super::{
    BYPASS_ADD_FORM,
    BYPASS_REMOVE_FORM,
    COUNT_FORM,
    CountingAction,
    FAIL_ROLE_FORM,
    MODE_FORM,
    PAGE,
    RULES_FORM,
    WEBHOOK_FORM,
    channel_section,
};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::confirm_dialog::confirm_dialog;
use crate::components::field_row::{
    Range,
    form_summary,
    select_row,
    text_row,
    toggle_row,
};
use crate::components::flash::flash;
use crate::components::pickers::{Role, SelectOption, role_options};
use crate::components::save_bar::save_bar;
use crate::engagement::counting::CountingPage;
use crate::engagement::{channel_label, role_label};

const ROLES_UNAVAILABLE: &str = "Couldn't reach Discord, so the role list is unavailable and these settings can't be saved right now.";

pub(super) const fn flag(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

pub(super) fn role_choices(
    page: &CountingPage,
    skip: &[i64],
) -> std::result::Result<Vec<SelectOption>, &'static str> {
    let roles: Vec<Role> = page.roles.as_ref().map_or_default(|roles| {
        roles
            .iter()
            .filter(|role| !skip.iter().any(|id| id.to_string() == role.id))
            .map(Role::from)
            .collect()
    });

    role_options(
        page.roles.as_ref().map(|_| roles.as_slice()).map_err(String::as_str),
    )
    .ok()
    .ok_or(ROLES_UNAVAILABLE)
}

#[component]
pub(super) async fn channel_panel(
    cx: &Cx,
    guild_id: &str,
    page: &CountingPage,
    config: &ChannelConfig,
    state: &PageState,
) -> Result<impl View> {
    let cid = config.channel_id.to_string();
    let section = channel_section(config.channel_id);
    let title_id = format!("{section}-title");
    let channels = page.channels.as_deref().unwrap_or_default();
    let heading = format!("Settings for {}", channel_label(channels, &cid));

    Ok(view! {
        <section
            class="settings-section"
            id=(section.as_str())
            aria-labelledby=(title_id.as_str())
        >
            <h2 class="label" id=(title_id.as_str())>(heading.as_str())</h2>
            flash(notice: state.notice_for(&section))
            <p class="field-hint">"Changes reach the bot within a minute."</p>
            rules_form(guild_id: guild_id, page: page, config: config, state: state)
            goal_form(guild_id: guild_id, config: config, state: state)
            mode_form(guild_id: guild_id, config: config, state: state)
            count_form(guild_id: guild_id, page: page, config: config, state: state)
            fail_role_form(guild_id: guild_id, page: page, config: config, state: state)
            unique_roles_form(
                guild_id: guild_id,
                page: page,
                config: config,
                state: state
            )
            timeout_form(guild_id: guild_id, page: page, config: config, state: state)
            bypass_forms(guild_id: guild_id, page: page, config: config, state: state)
            message_filters(guild_id: guild_id, page: page, config: config, state: state)
            automations(guild_id: guild_id, page: page, config: config, state: state)
            position_roles(
                guild_id: guild_id,
                page: page,
                config: config,
                state: state
            )
            liveboard_form(
                guild_id: guild_id,
                page: page,
                config: config,
                state: state
            )
            webhook_form(guild_id: guild_id, page: page, config: config, state: state)
            history(page: page, config: config)
        </section>
    }
    .boxed())
}

#[component]
async fn rules_form(
    cx: &Cx,
    guild_id: &str,
    page: &CountingPage,
    config: &ChannelConfig,
    state: &PageState,
) -> Result<impl View> {
    let cid = config.channel_id.to_string();
    let form = format!("{RULES_FORM}-{cid}");
    let sent = state.sent_for_channel(RULES_FORM, config.channel_id);
    let consecutive = config.consecutive.to_string();
    let cooldown = config.cooldown_secs.to_string();
    let checkpoint = config.checkpoint_every.to_string();
    let render_help = if page.pro {
        "Shows the typeset sum under a counted math message."
    } else {
        "Needs Zayden Pro. Saved now, it takes effect once the server has Pro."
    };
    let talking = sent.value("talking", flag(config.talking)) == "true";
    let ignore_bots = sent.value("ignore_bots", flag(config.ignore_bots)) == "true";
    let math = sent.value("math", flag(config.math)) == "true";
    let delete_wrong =
        sent.value("delete_wrong", flag(config.delete_wrong)) == "true";
    let render_math = sent.value("render_math", flag(config.render_math)) == "true";
    let topic = sent.value("topic", flag(config.topic)) == "true";
    let easter_eggs = sent.value("easter_eggs", flag(config.easter_eggs)) == "true";
    let global_listed =
        sent.value("global_listed", flag(config.global_listed)) == "true";
    let status = page
        .rows
        .iter()
        .find(|row| row.channel_id == config.channel_id)
        .map_or(GlobalStatus::Ranked, |row| {
            GlobalStatus::of(row.run_solo, row.run_no_fail, config.global_listed)
        });
    let global_help = format!(
        "{} Solo runs (consecutive 0) and no-fail runs (checkpoints or a set count) are never ranked.",
        status.label()
    );

    Ok(view! {
        <form
            method="post"
            action=(form_action(guild_id, PAGE, CountingAction::SaveRules))
            data-pending=""
            data-dirty-guard=""
        >
            if let Some(message) = sent.summary() {
                form_summary(form: &form, message: message)
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <input type="hidden" name="channel_id" value=(cid.as_str())>
            text_row(
                form: &form,
                name: "consecutive",
                label: "Consecutive",
                value: sent.value("consecutive", &consecutive),
                range: Some(Range { min: 0, max: Some(10) }),
                help: Some(
                    "Other counters a member must wait for before counting again. 0 lets the same member repeat.",
                ),
                error: sent.error("consecutive")
            )
            text_row(
                form: &form,
                name: "cooldown",
                label: "Cooldown (seconds)",
                value: sent.value("cooldown", &cooldown),
                range: Some(Range { min: 0, max: Some(86_400) }),
                help: Some("0 turns it off."),
                error: sent.error("cooldown")
            )
            text_row(
                form: &form,
                name: "checkpoint",
                label: "Checkpoint every",
                value: sent.value("checkpoint", &checkpoint),
                range: Some(Range { min: 0, max: Some(1_000_000) }),
                help: Some(
                    "A fail falls back to the last checkpoint instead of 0. 0 turns checkpoints off.",
                ),
                error: sent.error("checkpoint")
            )
            toggle_row(
                form: &form,
                name: "talking",
                label: "Allow chatting after the number",
                value: talking
            )
            toggle_row(
                form: &form,
                name: "ignore_bots",
                label: "Ignore bot messages",
                value: ignore_bots
            )
            toggle_row(
                form: &form,
                name: "math",
                label: "Accept math expressions",
                value: math,
                help: Some("Only in the Decimal and Decimals systems.")
            )
            toggle_row(
                form: &form,
                name: "delete_wrong",
                label: "Delete wrong counts and non-counts",
                value: delete_wrong
            )
            toggle_row(
                form: &form,
                name: "render_math",
                label: "Reply with an image of math counts",
                value: render_math,
                help: Some(render_help)
            )
            toggle_row(
                form: &form,
                name: "topic",
                label: "Show next number and goal in the channel topic",
                value: topic,
                help: Some("Updated at most every 10 minutes.")
            )
            toggle_row(
                form: &form,
                name: "easter_eggs",
                label: "Milestone reactions (69, 100, 1000, palindromes…)",
                value: easter_eggs,
                help: Some("Decimal system only.")
            )
            toggle_row(
                form: &form,
                name: "global_listed",
                label: "Show this channel on global leaderboards",
                value: global_listed,
                help: Some(global_help.as_str())
            )
            save_bar()
        </form>
    }
    .boxed())
}

#[component]
async fn mode_form(
    cx: &Cx,
    guild_id: &str,
    config: &ChannelConfig,
    state: &PageState,
) -> Result<impl View> {
    let cid = config.channel_id.to_string();
    let form = format!("{MODE_FORM}-{cid}");
    let sent = state.sent_for_channel(MODE_FORM, config.channel_id);
    let (stored_start, stored_step) = match config.sequence {
        Sequence::Step { start, step } => (start.to_string(), step.to_string()),
        Sequence::Primes
        | Sequence::Squares
        | Sequence::Triangular
        | Sequence::Fibonacci => ("1".to_owned(), "1".to_owned()),
    };
    let systems: std::result::Result<Vec<SelectOption>, &str> =
        Ok(NumberSystem::ALL
            .iter()
            .map(|system| SelectOption {
                value: system.as_db().to_owned(),
                label: system.label().to_owned(),
            })
            .collect());
    let sequences: std::result::Result<Vec<SelectOption>, &str> = Ok([
        ("step", "Count by a step"),
        ("primes", "Primes"),
        ("squares", "Squares"),
        ("triangular", "Triangular numbers"),
        ("fibonacci", "Fibonacci"),
    ]
    .into_iter()
    .map(|(value, label)| SelectOption {
        value: value.to_owned(),
        label: label.to_owned(),
    })
    .collect());

    Ok(view! {
        <form
            method="post"
            action=(form_action(guild_id, PAGE, CountingAction::SaveMode))
            data-pending=""
        >
            if let Some(message) = sent.summary() {
                form_summary(form: &form, message: message)
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <input type="hidden" name="channel_id" value=(cid.as_str())>
            select_row(
                form: &form,
                name: "system",
                label: "Number system",
                selected: sent.value("system", config.system.as_db()),
                options: systems,
                required: true,
                error: sent.error("system")
            )
            select_row(
                form: &form,
                name: "sequence",
                label: "Sequence",
                selected: sent.value("sequence", config.sequence.kind()),
                options: sequences,
                required: true,
                error: sent.error("sequence")
            )
            text_row(
                form: &form,
                name: "start",
                label: "Start",
                value: sent.value("start", &stored_start),
                input_type: "number",
                step: Some("1"),
                help: Some(
                    "Used by Count by a step only. Negative steps count down. Decimals counts in tenths (15 = 1.5); Time counts seconds."
                ),
                error: sent.error("start")
            )
            text_row(
                form: &form,
                name: "step",
                label: "Step",
                value: sent.value("step", &stored_step),
                input_type: "number",
                step: Some("1"),
                help: Some(
                    "Used by Count by a step only. Negative steps count down. Decimals counts in tenths (15 = 1.5); Time counts seconds."
                ),
                error: sent.error("step")
            )
            <div class="form-actions">
                confirm_dialog(
                    trigger: "Save mode",
                    title: "Change the counting mode?",
                    description: Some(
                        "The current run is reset to the start. Best and fails are kept.",
                    ),
                    confirm: "Change mode",
                    trigger_variant: ButtonVariant::Secondary
                )
            </div>
        </form>
        <p class="field-hint">"Saving the same mode again changes nothing."</p>
    }
    .boxed())
}

#[component]
async fn count_form(
    cx: &Cx,
    guild_id: &str,
    page: &CountingPage,
    config: &ChannelConfig,
    state: &PageState,
) -> Result<impl View> {
    let cid = config.channel_id.to_string();
    let form = format!("{COUNT_FORM}-{cid}");
    let sent = state.sent_for_channel(COUNT_FORM, config.channel_id);
    let next = page
        .rows
        .iter()
        .find(|row| row.channel_id == config.channel_id)
        .and_then(|row| {
            expected(&row.state, row.rules).map(|number| row.system.format(number))
        })
        .unwrap_or_else(|| "-".to_owned());
    let next_text = format!("Next number: {next}");

    Ok(view! {
        <form
            method="post"
            action=(form_action(guild_id, PAGE, CountingAction::SetCount))
            data-pending=""
        >
            if let Some(message) = sent.summary() {
                form_summary(form: &form, message: message)
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <input type="hidden" name="channel_id" value=(cid.as_str())>
            text_row(
                form: &form,
                name: "value",
                label: "Last number counted",
                value: sent.value("value", ""),
                input_type: "number",
                step: Some("1"),
                help: Some(
                    "Leave empty to restart. The current run is reset. Decimals counts in tenths (15 = 1.5); Time counts seconds."
                ),
                error: sent.error("value")
            )
            <div class="form-actions">
                confirm_dialog(
                    trigger: "Set count",
                    title: "Set the count?",
                    description: Some(
                        "The current run is reset; the next number follows the one you set.",
                    ),
                    confirm: "Set count",
                    trigger_variant: ButtonVariant::Secondary
                )
            </div>
        </form>
        <p class="field-hint">(next_text.as_str())</p>
    }
    .boxed())
}

#[component]
async fn fail_role_form(
    cx: &Cx,
    guild_id: &str,
    page: &CountingPage,
    config: &ChannelConfig,
    state: &PageState,
) -> Result<impl View> {
    let cid = config.channel_id.to_string();
    let form = format!("{FAIL_ROLE_FORM}-{cid}");
    let sent = state.sent_for_channel(FAIL_ROLE_FORM, config.channel_id);
    let stored_role = config.fail_role_id.map_or_default(|id| id.to_string());
    let stored_minutes = (config.fail_role_secs / 60).to_string();
    let options = role_choices(page, &[]);

    Ok(view! {
        <form
            method="post"
            action=(form_action(guild_id, PAGE, CountingAction::SaveFailRole))
            data-pending=""
            data-dirty-guard=""
        >
            if let Some(message) = sent.summary() {
                form_summary(form: &form, message: message)
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <input type="hidden" name="channel_id" value=(cid.as_str())>
            select_row(
                form: &form,
                name: "role_id",
                label: "Fail role",
                selected: sent.value("role_id", &stored_role),
                options: options,
                empty: "(none)",
                help: Some(
                    "Given to whoever ruins the count. It must be a plain role, and you need Manage Roles.",
                ),
                error: sent.error("role_id")
            )
            text_row(
                form: &form,
                name: "minutes",
                label: "Fail role minutes",
                value: sent.value("minutes", &stored_minutes),
                range: Some(Range { min: 0, max: Some(43_200) }),
                help: Some("0 keeps the role until removed by hand."),
                error: sent.error("minutes")
            )
            save_bar()
        </form>
    }
    .boxed())
}

#[component]
async fn bypass_item(
    cx: &Cx,
    guild_id: &str,
    cid: &str,
    role_id: i64,
    label: String,
) -> Result<impl View> {
    let action = form_action(guild_id, PAGE, CountingAction::RemoveBypass);
    let role = role_id.to_string();
    let trigger_label = format!("Remove {label}");

    Ok(view! {
        <li class="flex items-center gap-2">
            <span>(label.as_str())</span>
            <form method="post" action=(action) data-pending="">
                <input type="hidden" name="guild" value=(guild_id)>
                <input type="hidden" name="channel_id" value=(cid)>
                <input type="hidden" name="role_id" value=(role.as_str())>
                <button
                    type="submit"
                    class=(button_variants(ButtonVariant::Ghost, ButtonSize::Sm))
                    aria-label=(trigger_label.as_str())
                >
                    "Remove"
                </button>
            </form>
        </li>
    })
}

#[component]
async fn bypass_forms(
    cx: &Cx,
    guild_id: &str,
    page: &CountingPage,
    config: &ChannelConfig,
    state: &PageState,
) -> Result<impl View> {
    let cid = config.channel_id.to_string();
    let add_form = format!("{BYPASS_ADD_FORM}-{cid}");
    let remove_form = format!("{BYPASS_REMOVE_FORM}-{cid}");
    let sent_add = state.sent_for_channel(BYPASS_ADD_FORM, config.channel_id);
    let sent_remove = state.sent_for_channel(BYPASS_REMOVE_FORM, config.channel_id);
    let infos = page.roles.as_deref().unwrap_or_default();
    let options = role_choices(page, &config.bypass_role_ids);
    let hint = format!(
        "{} of {MAX_BYPASS_ROLES}. Members with these roles can chat by starting a message with !",
        config.bypass_role_ids.len()
    );

    Ok(view! {
        <h3 class="label">"Bypass roles"</h3>
        if let Some(message) = sent_remove.summary() {
            form_summary(form: &remove_form, message: message, outcome: "Not removed")
        }
        if config.bypass_role_ids.is_empty() {
            <p class="page-lead">"No bypass roles."</p>
        } else {
            <ul class="flex flex-col gap-2">
                #[key(*role_id)]
                for role_id in &config.bypass_role_ids {
                    bypass_item(
                        guild_id: guild_id,
                        cid: &cid,
                        role_id: *role_id,
                        label: role_label(infos, &role_id.to_string())
                    )
                }
            </ul>
        }
        <form
            method="post"
            action=(form_action(guild_id, PAGE, CountingAction::AddBypass))
            data-pending=""
        >
            if let Some(message) = sent_add.summary() {
                form_summary(form: &add_form, message: message, outcome: "Not added")
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <input type="hidden" name="channel_id" value=(cid.as_str())>
            select_row(
                form: &add_form,
                name: "role_id",
                label: "Add a bypass role",
                selected: sent_add.value("role_id", ""),
                options: options,
                required: true,
                empty: "(pick a role)",
                error: sent_add.error("role_id")
            )
            <div class="form-actions">
                <button
                    type="submit"
                    class=(button_variants(ButtonVariant::Secondary, ButtonSize::Md))
                    data-pending-label="Adding\u{2026}"
                >
                    "Add role"
                </button>
            </div>
        </form>
        <p class="field-hint">(hint.as_str())</p>
    }
    .boxed())
}

#[component]
async fn webhook_form(
    cx: &Cx,
    guild_id: &str,
    page: &CountingPage,
    config: &ChannelConfig,
    state: &PageState,
) -> Result<impl View> {
    let cid = config.channel_id.to_string();
    let form = format!("{WEBHOOK_FORM}-{cid}");
    let sent = state.sent_for_channel(WEBHOOK_FORM, config.channel_id);
    let enabled = sent.value("enabled", flag(config.webhook)) == "true";
    let help = if page.pro {
        "Zayden reposts each count under the member's name and avatar. Needs Manage Webhooks in the channel."
    } else {
        "Needs Zayden Pro."
    };

    Ok(view! {
        <form
            method="post"
            action=(form_action(guild_id, PAGE, CountingAction::SaveWebhook))
            data-pending=""
            data-dirty-guard=""
        >
            if let Some(message) = sent.summary() {
                form_summary(form: &form, message: message)
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <input type="hidden" name="channel_id" value=(cid.as_str())>
            toggle_row(
                form: &form,
                name: "enabled",
                label: "Repost counts through a webhook",
                value: enabled,
                help: Some(help),
                error: sent.error("enabled")
            )
            save_bar(label: "Save")
        </form>
    }
    .boxed())
}
