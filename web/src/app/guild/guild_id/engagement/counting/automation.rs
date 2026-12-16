use counting::automation::{FREE_RULES, PRO_RULES, action_text, trigger_text};
use counting::automation_store::POSITION_ROLE_CAP;
use counting::settings::ChannelConfig;
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, component, view};

use super::channel::role_choices;
use super::{
    AUTOMATION_ADD_FORM,
    AUTOMATION_REMOVE_FORM,
    CountingAction,
    LIVEBOARD_FORM,
    PAGE,
    POSITION_ADD_FORM,
    POSITION_REMOVE_FORM,
    UNLOCK_FORM,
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
    textarea_row,
};
use crate::components::pickers::{Channel, SelectOption, channel_options};
use crate::components::plan_note::plan_note;
use crate::components::save_bar::save_bar;
use crate::engagement::counting::CountingPage;
use crate::engagement::games::CHANNELS_UNAVAILABLE;
use crate::engagement::{TEXT_KINDS, channel_label, role_label};

fn options(pairs: &[(&str, &str)]) -> Vec<SelectOption> {
    pairs
        .iter()
        .map(|(value, label)| SelectOption {
            value: (*value).to_owned(),
            label: (*label).to_owned(),
        })
        .collect()
}

#[component]
async fn automation_item(
    cx: &Cx,
    guild_id: &str,
    cid: &str,
    rule_id: i64,
    text: String,
) -> Result<impl View> {
    let action = form_action(guild_id, PAGE, CountingAction::RemoveAutomation);
    let rule = rule_id.to_string();
    let confirm_title = format!("Remove “{text}”?");
    let trigger_label = format!("Remove {text}");

    Ok(view! {
        <li class="flex items-center gap-2">
            <span>(text.as_str())</span>
            <form method="post" action=(action) data-pending="">
                <input type="hidden" name="guild" value=(guild_id)>
                <input type="hidden" name="channel_id" value=(cid)>
                <input type="hidden" name="rule_id" value=(rule.as_str())>
                confirm_dialog(
                    trigger: "Remove",
                    title: &confirm_title,
                    description: Some("It stops running right away."),
                    confirm: "Remove automation",
                    trigger_label: Some(&trigger_label)
                )
            </form>
        </li>
    })
}

#[component]
pub(super) async fn automations(
    cx: &Cx,
    guild_id: &str,
    page: &CountingPage,
    config: &ChannelConfig,
    state: &PageState,
) -> Result<impl View> {
    let cid = config.channel_id.to_string();
    let add_form = format!("{AUTOMATION_ADD_FORM}-{cid}");
    let remove_form = format!("{AUTOMATION_REMOVE_FORM}-{cid}");
    let sent = state.sent_for_channel(AUTOMATION_ADD_FORM, config.channel_id);
    let sent_remove =
        state.sent_for_channel(AUTOMATION_REMOVE_FORM, config.channel_id);
    let unlock_form = format!("{UNLOCK_FORM}-{cid}");
    let sent_unlock = state.sent_for_channel(UNLOCK_FORM, config.channel_id);
    let rules = &page.extras_for(config.channel_id).automations;
    let infos = page.roles.as_deref().unwrap_or_default();
    let limit = if page.pro { PRO_RULES } else { FREE_RULES };
    let hint = format!("{} of {limit} automations.", rules.len());
    let over = !page.pro && rules.len() > FREE_RULES;
    let triggers = Ok(options(&[
        ("each", "Every N counts"),
        ("at", "At count #N"),
        ("at_least", "Every count from #N"),
        ("score", "When a member reaches N correct counts"),
        ("fail", "When the count is ruined"),
        ("regex", "When a count matches a pattern"),
    ]));
    let actions = Ok(options(&[
        ("add_role", "Give a role"),
        ("remove_role", "Remove a role"),
        ("unique_role", "Move a role to them"),
        ("pin", "Pin the count"),
        ("message", "Send a message"),
        ("react", "React"),
        ("lock", "Lock the channel"),
        ("set_count", "Set the count"),
    ]));

    Ok(view! {
        <h3 class="label">"Automations"</h3>
        <p class="field-hint">(hint.as_str())</p>
        if !page.pro {
            plan_note(tier: "Pro", text: "Zayden Pro allows up to 25 automations per channel.")
        }
        if over {
            <p class="field-hint">"Only the first 3 run without Zayden Pro."</p>
        }
        if let Some(message) = sent_remove.summary() {
            form_summary(form: &remove_form, message: message, outcome: "Not removed")
        }
        if rules.is_empty() {
            <p class="page-lead">"No automations."</p>
        } else {
            <ul class="flex flex-col gap-2">
                #[key(rule.id)]
                for rule in rules {
                    automation_item(
                        guild_id: guild_id,
                        cid: &cid,
                        rule_id: rule.id,
                        text: format!(
                            "{} → {}",
                            trigger_text(&rule.trigger),
                            action_text(&rule.action, &|id| role_label(infos, &id.to_string())),
                        )
                    )
                }
            </ul>
        }
        <form
            method="post"
            action=(form_action(guild_id, PAGE, CountingAction::AddAutomation))
            data-pending=""
        >
            if let Some(message) = sent.summary() {
                form_summary(form: &add_form, message: message, outcome: "Not added")
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <input type="hidden" name="channel_id" value=(cid.as_str())>
            select_row(
                form: &add_form,
                name: "trigger",
                label: "When",
                selected: sent.value("trigger", "each"),
                options: triggers,
                required: true,
                error: sent.error("trigger")
            )
            text_row(
                form: &add_form,
                name: "n",
                label: "N",
                value: sent.value("n", ""),
                input_type: "number",
                step: Some("1"),
                help: Some("Ignored for When the count is ruined."),
                error: sent.error("n")
            )
            select_row(
                form: &add_form,
                name: "action",
                label: "Then",
                selected: sent.value("action", "add_role"),
                options: actions,
                required: true,
                error: sent.error("action")
            )
            select_row(
                form: &add_form,
                name: "role_id",
                label: "Role",
                selected: sent.value("role_id", ""),
                options: role_choices(page, &[]),
                empty: "(none)",
                help: Some("For role actions."),
                error: sent.error("role_id")
            )
            text_row(
                form: &add_form,
                name: "pattern",
                label: "Pattern",
                value: sent.value("pattern", ""),
                max_length: Some(200),
                help: Some("For the pattern trigger."),
                error: sent.error("pattern")
            )
            text_row(
                form: &add_form,
                name: "target",
                label: "Count to set",
                value: sent.value("target", ""),
                input_type: "number",
                step: Some("1"),
                help: Some("For Set the count: the count value to jump to."),
                error: sent.error("target")
            )
            textarea_row(
                form: &add_form,
                name: "content",
                label: "Message or emoji",
                value: sent.value("content", ""),
                rows: 3,
                help: Some(
                    "Message text or a single emoji. Placeholders: {user} {channel} {count} {idx} {next}.",
                ),
                error: sent.error("content")
            )
            <div class="form-actions">
                <button
                    type="submit"
                    class=(button_variants(ButtonVariant::Secondary, ButtonSize::Md))
                    data-pending-label="Adding\u{2026}"
                >
                    "Add automation"
                </button>
            </div>
        </form>
        <form
            method="post"
            action=(form_action(guild_id, PAGE, CountingAction::UnlockChannel))
            data-pending=""
        >
            if let Some(message) = sent_unlock.summary() {
                form_summary(form: &unlock_form, message: message, outcome: "Not unlocked")
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <input type="hidden" name="channel_id" value=(cid.as_str())>
            <p class="field-hint">"Lock stops everyone sending messages."</p>
            <div class="form-actions">
                <button
                    type="submit"
                    class=(button_variants(ButtonVariant::Secondary, ButtonSize::Md))
                    data-pending-label="Unlocking\u{2026}"
                >
                    "Unlock channel"
                </button>
            </div>
        </form>
    }
    .boxed())
}

#[component]
async fn position_item(
    cx: &Cx,
    guild_id: &str,
    cid: &str,
    role_id: i64,
    text: String,
) -> Result<impl View> {
    let action = form_action(guild_id, PAGE, CountingAction::RemovePositionRole);
    let role = role_id.to_string();
    let trigger_label = format!("Remove {text}");

    Ok(view! {
        <li class="flex items-center gap-2">
            <span>(text.as_str())</span>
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
pub(super) async fn position_roles(
    cx: &Cx,
    guild_id: &str,
    page: &CountingPage,
    config: &ChannelConfig,
    state: &PageState,
) -> Result<impl View> {
    let cid = config.channel_id.to_string();
    let add_form = format!("{POSITION_ADD_FORM}-{cid}");
    let remove_form = format!("{POSITION_REMOVE_FORM}-{cid}");
    let sent = state.sent_for_channel(POSITION_ADD_FORM, config.channel_id);
    let sent_remove =
        state.sent_for_channel(POSITION_REMOVE_FORM, config.channel_id);
    let rows = &page.extras_for(config.channel_id).position_roles;
    let infos = page.roles.as_deref().unwrap_or_default();
    let hint = format!(
        "{} of {POSITION_ROLE_CAP}. Updated every few minutes from the all-time top counters of this channel.",
        rows.len()
    );

    Ok(view! {
        <h3 class="label">"Position roles"</h3>
        if !page.pro {
            plan_note(tier: "Pro", text: "Position roles need Zayden Pro.")
            if !rows.is_empty() {
                <p class="field-hint">"Paused until the server has Zayden Pro."</p>
            }
        }
        if let Some(message) = sent_remove.summary() {
            form_summary(form: &remove_form, message: message, outcome: "Not removed")
        }
        if rows.is_empty() {
            <p class="page-lead">"No position roles."</p>
        } else {
            <ul class="flex flex-col gap-2">
                #[key(row.role_id)]
                for row in rows {
                    position_item(
                        guild_id: guild_id,
                        cid: &cid,
                        role_id: row.role_id,
                        text: format!(
                            "{} — top {}",
                            role_label(infos, &row.role_id.to_string()),
                            row.top_n
                        )
                    )
                }
            </ul>
        }
        <form
            method="post"
            action=(form_action(guild_id, PAGE, CountingAction::AddPositionRole))
            data-pending=""
        >
            if let Some(message) = sent.summary() {
                form_summary(form: &add_form, message: message, outcome: "Not added")
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <input type="hidden" name="channel_id" value=(cid.as_str())>
            select_row(
                form: &add_form,
                name: "role_id",
                label: "Role",
                selected: sent.value("role_id", ""),
                options: role_choices(page, &[]),
                required: true,
                empty: "(pick a role)",
                error: sent.error("role_id")
            )
            text_row(
                form: &add_form,
                name: "top_n",
                label: "Top",
                value: sent.value("top_n", ""),
                range: Some(Range { min: 1, max: Some(25) }),
                required: true,
                error: sent.error("top_n")
            )
            <div class="form-actions">
                <button
                    type="submit"
                    class=(button_variants(ButtonVariant::Secondary, ButtonSize::Md))
                    data-pending-label="Adding\u{2026}"
                >
                    "Add position role"
                </button>
            </div>
        </form>
        <p class="field-hint">(hint.as_str())</p>
    }
    .boxed())
}

#[component]
pub(super) async fn liveboard_form(
    cx: &Cx,
    guild_id: &str,
    page: &CountingPage,
    config: &ChannelConfig,
    state: &PageState,
) -> Result<impl View> {
    let cid = config.channel_id.to_string();
    let form = format!("{LIVEBOARD_FORM}-{cid}");
    let sent = state.sent_for_channel(LIVEBOARD_FORM, config.channel_id);
    let liveboard = &page.extras_for(config.channel_id).liveboard;
    let stored =
        liveboard.map_or_default(|board| board.target_channel_id.to_string());
    let all: Vec<Channel> = page
        .channels
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(Channel::from)
        .collect();
    let built = channel_options(
        page.channels.as_ref().map(|_| all.as_slice()).map_err(String::as_str),
        TEXT_KINDS,
    );
    let channel_choices = built.ok().ok_or(CHANNELS_UNAVAILABLE);
    let current = liveboard.map(|board| {
        channel_label(
            page.channels.as_deref().unwrap_or_default(),
            &board.target_channel_id.to_string(),
        )
    });
    let help = if page.pro {
        "A live scoreboard message, refreshed every few minutes."
    } else {
        "Pick a channel to save it now; it posts once the server has Zayden Pro."
    };

    Ok(view! {
        <h3 class="label">"Liveboard"</h3>
        if !page.pro {
            plan_note(tier: "Pro", text: "Liveboards need Zayden Pro.")
            if let Some(name) = current.as_deref() {
                <p class="field-hint">(format!("Paused until the server has Zayden Pro ({name})."))</p>
            }
        }
        <form
            method="post"
            action=(form_action(guild_id, PAGE, CountingAction::SaveLiveboard))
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
                name: "target_channel_id",
                label: "Liveboard channel",
                selected: sent.value("target_channel_id", &stored),
                options: channel_choices,
                empty: "(off)",
                help: Some(help),
                error: sent.error("target_channel_id")
            )
            save_bar()
        </form>
    }
    .boxed())
}
