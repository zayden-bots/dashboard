use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, component, view};

use super::{ADD_PIE_FORM, ArcadeAction, PAGE, PIES, RATE_FORM, REMOVE_PIE_FORM};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::confirm_dialog::confirm_dialog;
use crate::components::data_table::{data_cell, data_row, data_table};
use crate::components::field_row::{Range, form_summary, select_row, text_row};
use crate::components::flash::flash;
use crate::components::pickers::{Channel, channel_options};
use crate::components::save_bar::save_bar;
use crate::engagement::arcade::{ArcadePage, MAX_PIE_CHANNELS};
use crate::engagement::games::CHANNELS_UNAVAILABLE;
use crate::engagement::{TEXT_KINDS, channel_label, unconfigured_channels};

#[component]
pub(super) async fn pie_section(
    cx: &Cx,
    guild_id: &str,
    page: &ArcadePage,
    state: &PageState,
) -> Result<impl View> {
    let sent_add = state.sent(ADD_PIE_FORM);
    let sent_rate = state.sent(RATE_FORM);
    let remove_summary = state.sent(REMOVE_PIE_FORM).summary();
    let channels = page.channels.as_deref().unwrap_or_default();
    let listed: Vec<String> =
        page.config.pie_channel_ids.iter().map(ToString::to_string).collect();
    let free: Vec<Channel> =
        unconfigured_channels(channels, &listed).iter().map(Channel::from).collect();
    let built = channel_options(
        page.channels.as_ref().map(|_| free.as_slice()).map_err(String::as_str),
        TEXT_KINDS,
    );
    let options = built.ok().ok_or(CHANNELS_UNAVAILABLE);
    let can_add = page.config.pie_channel_ids.len() < MAX_PIE_CHANNELS;
    let rate = page.config.pie_rate.to_string();

    Ok(view! {
        <section class="settings-section" id=(PIES) aria-labelledby="arcade-pies-title">
            <h2 class="label" id="arcade-pies-title">"Pie catch"</h2>
            <p class="page-lead">
                "A message in a pie channel can drop a pie for members to catch. Up to 10 channels."
            </p>
            flash(notice: state.notice_for(PIES))
            if let Some(message) = remove_summary {
                form_summary(
                    form: REMOVE_PIE_FORM,
                    message: message,
                    outcome: "Not removed"
                )
            }
            if page.config.pie_channel_ids.is_empty() {
                <p class="page-lead">"No pie channels yet."</p>
            } else {
                data_table(
                    caption: "Pie channels",
                    columns: &["Channel", "Action"],
                    #[key(*id)]
                    for id in &page.config.pie_channel_ids {
                        pie_row(
                            guild_id: guild_id,
                            label: channel_label(channels, &id.to_string()),
                            id: *id
                        )
                    }
                )
            }
            if can_add {
                <form
                    method="post"
                    action=(form_action(guild_id, PAGE, ArcadeAction::AddPie))
                    data-pending=""
                    data-dirty-guard=""
                >
                    if let Some(message) = sent_add.summary() {
                        form_summary(
                            form: ADD_PIE_FORM,
                            message: message,
                            outcome: "Not added"
                        )
                    }
                    <input type="hidden" name="guild" value=(guild_id)>
                    select_row(
                        form: ADD_PIE_FORM,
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
                            class=(button_variants(
                                ButtonVariant::Secondary,
                                ButtonSize::Md,
                            ))
                            data-pending-label="Adding\u{2026}"
                        >
                            "Add channel"
                        </button>
                    </div>
                </form>
            } else {
                if let Some(message) = sent_add.summary() {
                    form_summary(
                        form: ADD_PIE_FORM,
                        message: message,
                        outcome: "Not added"
                    )
                }
                <p class="field-hint">
                    "10 of 10 pie channels used. Remove one to add another."
                </p>
            }
            <form
                method="post"
                action=(form_action(guild_id, PAGE, ArcadeAction::Rate))
                data-pending=""
                data-dirty-guard=""
            >
                if let Some(message) = sent_rate.summary() {
                    form_summary(form: RATE_FORM, message: message)
                }
                <input type="hidden" name="guild" value=(guild_id)>
                text_row(
                    form: RATE_FORM,
                    name: "rate",
                    label: "Pie chance (%)",
                    value: sent_rate.value("rate", &rate),
                    range: Some(Range { min: 0, max: Some(100) }),
                    required: true,
                    help: Some(
                        "Chance that a message drops a pie. At most one pie per channel every 2 minutes.",
                    ),
                    error: sent_rate.error("rate")
                )
                save_bar(notice: None)
            </form>
        </section>
    }
    .boxed())
}

#[component]
async fn pie_row(
    cx: &Cx,
    guild_id: &str,
    label: String,
    id: i64,
) -> Result<impl View> {
    let action = form_action(guild_id, PAGE, ArcadeAction::RemovePie);
    let channel = id.to_string();
    let confirm_title = format!("Stop pies in {label}?");
    let trigger_label = format!("Remove {label}");

    Ok(view! {
        data_row(
            data_cell(label: "Channel", header: true, (label.as_str()))
            data_cell(
                label: "Action",
                <form method="post" action=(action) data-pending="">
                    <input type="hidden" name="guild" value=(guild_id)>
                    <input type="hidden" name="channel_id" value=(channel.as_str())>
                    confirm_dialog(
                        trigger: "Remove",
                        title: &confirm_title,
                        description: Some("Pies stop dropping there. Scores are kept."),
                        confirm: "Remove channel",
                        trigger_label: Some(&trigger_label)
                    )
                </form>
            )
        )
    })
}
