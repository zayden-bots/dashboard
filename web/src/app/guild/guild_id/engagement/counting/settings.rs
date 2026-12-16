use counting::engine::{expected, format_saves};
use counting::settings::{ChannelConfig, FREE_CHANNELS, PRO_CHANNELS};
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, component, view};

use super::{
    ADD_FORM,
    CAP_FORM,
    CHANNELS,
    CountingAction,
    PAGE,
    REMOVE_FORM,
    SAVES,
};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::confirm_dialog::confirm_dialog;
use crate::components::data_table::{data_cell, data_row, data_table};
use crate::components::field_row::{Range, form_summary, select_row, text_row};
use crate::components::flash::flash;
use crate::components::pickers::{Channel, channel_options};
use crate::components::plan_note::plan_note;
use crate::components::save_bar::save_bar;
use crate::engagement::counting::CountingPage;
use crate::engagement::games::CHANNELS_UNAVAILABLE;
use crate::engagement::{TEXT_KINDS, channel_label, unconfigured_channels};

fn rules_summary(consecutive: u8, config: Option<&ChannelConfig>) -> String {
    let turns = match consecutive {
        0 => "same user may repeat".to_owned(),
        1 => "wait for 1 other counter".to_owned(),
        k => format!("wait for {k} other counters"),
    };
    let on_off = |on: bool| if on { "on" } else { "off" };

    config.map_or_else(
        || turns.clone(),
        |config| {
            let mut parts = vec![
                turns.clone(),
                format!("math {}", on_off(config.math)),
                format!("talking {}", on_off(config.talking)),
            ];
            if config.cooldown_secs > 0 {
                parts.push(format!("cooldown {}s", config.cooldown_secs));
            }
            if config.checkpoint_every > 0 {
                parts.push(format!("checkpoint every {}", config.checkpoint_every));
            }
            parts.join(", ")
        },
    )
}

#[component]
pub(super) async fn channels_section(
    cx: &Cx,
    guild_id: &str,
    page: &CountingPage,
    state: &PageState,
) -> Result<impl View> {
    let sent_add = state.sent(ADD_FORM);
    let remove_summary = state.sent(REMOVE_FORM).summary();
    let channels = page.channels.as_deref().unwrap_or_default();
    let listed: Vec<String> =
        page.rows.iter().map(|row| row.channel_id.to_string()).collect();
    let free: Vec<Channel> =
        unconfigured_channels(channels, &listed).iter().map(Channel::from).collect();
    let built = channel_options(
        page.channels.as_ref().map(|_| free.as_slice()).map_err(String::as_str),
        TEXT_KINDS,
    );
    let options = built.ok().ok_or(CHANNELS_UNAVAILABLE);
    let limit = if page.pro { PRO_CHANNELS } else { FREE_CHANNELS };
    let mut limit_text = format!("{} of {limit} channels in use.", page.rows.len());
    if !page.pro {
        limit_text.push_str(" Zayden Pro unlocks up to 5.");
    }

    Ok(view! {
        <section
            class="settings-section"
            id=(CHANNELS)
            aria-labelledby="counting-channels-title"
        >
            <h2 class="label" id="counting-channels-title">"Channels"</h2>
            flash(notice: state.notice_for(CHANNELS))
            if let Some(message) = remove_summary {
                form_summary(
                    form: REMOVE_FORM,
                    message: message,
                    outcome: "Not removed"
                )
            }
            if page.rows.is_empty() {
                <p class="page-lead">"No counting channels yet."</p>
            } else {
                data_table(
                    caption: "Counting channels",
                    columns: &[
                        "Channel",
                        "Next",
                        "Mode",
                        "Best",
                        "Fails",
                        "Rules",
                        "Action",
                    ],
                    #[key(row.channel_id)]
                    for row in &page.rows {
                        counting_row(
                            guild_id: guild_id,
                            label: channel_label(channels, &row.channel_id.to_string()),
                            next: expected(&row.state, row.rules).map_or_else(
                                || "-".to_owned(),
                                |next| row.system.format(next),
                            ),
                            mode: format!(
                                "{} · {}",
                                row.system.label(),
                                row.rules.sequence.describe(),
                            ),
                            best: row.state.best.to_string(),
                            fails: row.state.fails.to_string(),
                            rules: rules_summary(
                                row.rules.consecutive,
                                page
                                    .configs
                                    .iter()
                                    .find(|config| config.channel_id == row.channel_id),
                            ),
                            id: row.channel_id
                        )
                    }
                )
            }
            <form
                method="post"
                action=(form_action(guild_id, PAGE, CountingAction::AddChannel))
                data-pending=""
                data-dirty-guard=""
            >
                if let Some(message) = sent_add.summary() {
                    form_summary(form: ADD_FORM, message: message, outcome: "Not added")
                }
                <input type="hidden" name="guild" value=(guild_id)>
                select_row(
                    form: ADD_FORM,
                    name: "channel_id",
                    label: "Add a channel",
                    selected: sent_add.value("channel_id", ""),
                    options: options,
                    required: true,
                    error: sent_add.error("channel_id")
                )
                <div class="form-actions">
                    <button
                        type="submit"
                        class=(button_variants(ButtonVariant::Secondary, ButtonSize::Md))
                        data-pending-label="Adding\u{2026}"
                    >
                        "Add channel"
                    </button>
                </div>
            </form>
            <p class="field-hint">(limit_text.as_str())</p>
        </section>
    }
    .boxed())
}

#[component]
async fn counting_row(
    cx: &Cx,
    guild_id: &str,
    label: String,
    next: String,
    mode: String,
    best: String,
    fails: String,
    rules: String,
    id: i64,
) -> Result<impl View> {
    let action = form_action(guild_id, PAGE, CountingAction::RemoveChannel);
    let channel = id.to_string();
    let confirm_title = format!("Stop counting in {label}?");
    let trigger_label = format!("Remove {label}");

    Ok(view! {
        data_row(
            data_cell(label: "Channel", header: true, (label.as_str()))
            data_cell(label: "Next", (next.as_str()))
            data_cell(label: "Mode", (mode.as_str()))
            data_cell(label: "Best", (best.as_str()))
            data_cell(label: "Fails", (fails.as_str()))
            data_cell(label: "Rules", (rules.as_str()))
            data_cell(
                label: "Action",
                <form method="post" action=(action) data-pending="">
                    <input type="hidden" name="guild" value=(guild_id)>
                    <input type="hidden" name="channel_id" value=(channel.as_str())>
                    confirm_dialog(
                        trigger: "Remove",
                        title: &confirm_title,
                        description: Some(
                            "Counting stops there. The count, best and fails are kept.",
                        ),
                        confirm: "Remove channel",
                        trigger_label: Some(&trigger_label)
                    )
                </form>
            )
        )
    })
}

#[component]
pub(super) async fn saves_section(
    cx: &Cx,
    guild_id: &str,
    page: &CountingPage,
    state: &PageState,
) -> Result<impl View> {
    let held =
        format!("{} of {}", format_saves(page.saves.quarters), page.saves.cap);
    let sent = state.sent(CAP_FORM);
    let stored_cap = page.saves.cap.to_string();

    Ok(view! {
        <section
            class="settings-section"
            id=(SAVES)
            aria-labelledby="counting-saves-title"
        >
            <h2 class="label" id="counting-saves-title">"Saves"</h2>
            flash(notice: state.notice_for(SAVES))
            <dl class="flex flex-wrap gap-6">
                <div>
                    <dt class="label">"Server saves"</dt>
                    <dd>(held.as_str())</dd>
                </div>
            </dl>
            <form
                method="post"
                action=(form_action(guild_id, PAGE, CountingAction::SaveCap))
                data-pending=""
                data-dirty-guard=""
            >
                if let Some(message) = sent.summary() {
                    form_summary(form: CAP_FORM, message: message)
                }
                <input type="hidden" name="guild" value=(guild_id)>
                text_row(
                    form: CAP_FORM,
                    name: "cap",
                    label: "Save cap",
                    value: sent.value("cap", &stored_cap),
                    range: Some(Range { min: 1, max: Some(5) }),
                    required: true,
                    error: sent.error("cap")
                )
                save_bar()
            </form>
            <p class="field-hint">
                "Members earn a quarter save on their first count each day and can donate whole saves with /counting saves donate. The cap is 1 to 5 saves."
            </p>
            <p class="field-hint">
                "Members can buy one save a day for 5,000 coins with /counting saves buy (needs the economy module)."
            </p>
            if page.pro {
                <p class="field-hint">
                    "Zayden Pro refills server saves to the cap each month."
                </p>
            } else {
                plan_note(
                    tier: "Pro",
                    text: "Zayden Pro refills server saves to the cap each month."
                )
            }
        </section>
    }
    .boxed())
}
