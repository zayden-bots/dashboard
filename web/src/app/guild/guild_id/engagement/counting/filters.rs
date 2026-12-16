use counting::filter::MAX_FILTERS;
use counting::settings::ChannelConfig;
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, component, view};

use super::{CountingAction, FILTER_ADD_FORM, FILTER_REMOVE_FORM, PAGE};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::confirm_dialog::confirm_dialog;
use crate::components::field_row::{form_summary, text_row};
use crate::engagement::counting::CountingPage;

#[component]
async fn filter_item(
    cx: &Cx,
    guild_id: &str,
    cid: &str,
    filter_id: i64,
    pattern: String,
) -> Result<impl View> {
    let action = form_action(guild_id, PAGE, CountingAction::RemoveFilter);
    let id = filter_id.to_string();
    let confirm_title = format!("Remove filter {id}?");
    let trigger_label = format!("Remove filter {id}");

    Ok(view! {
        <li class="flex items-center gap-2">
            <code>(pattern.as_str())</code>
            <form method="post" action=(action) data-pending="">
                <input type="hidden" name="guild" value=(guild_id)>
                <input type="hidden" name="channel_id" value=(cid)>
                <input type="hidden" name="filter_id" value=(id.as_str())>
                confirm_dialog(
                    trigger: "Remove",
                    title: &confirm_title,
                    description: Some("Matching messages are counted again."),
                    confirm: "Remove filter",
                    trigger_label: Some(&trigger_label)
                )
            </form>
        </li>
    })
}

#[component]
pub(super) async fn message_filters(
    cx: &Cx,
    guild_id: &str,
    page: &CountingPage,
    config: &ChannelConfig,
    state: &PageState,
) -> Result<impl View> {
    let cid = config.channel_id.to_string();
    let add_form = format!("{FILTER_ADD_FORM}-{cid}");
    let remove_form = format!("{FILTER_REMOVE_FORM}-{cid}");
    let sent = state.sent_for_channel(FILTER_ADD_FORM, config.channel_id);
    let sent_remove = state.sent_for_channel(FILTER_REMOVE_FORM, config.channel_id);
    let rows = &page.extras_for(config.channel_id).filters;
    let hint = format!(
        "{} of {MAX_FILTERS}. Messages matching any filter are deleted and never counted. Bypass roles are exempt. Rust regex syntax; start with (?i) to ignore case.",
        rows.len()
    );

    Ok(view! {
        <h3 class="label">"Message filters"</h3>
        <p class="field-hint">(hint.as_str())</p>
        if let Some(message) = sent_remove.summary() {
            form_summary(form: &remove_form, message: message, outcome: "Not removed")
        }
        if rows.is_empty() {
            <p class="page-lead">"No filters."</p>
        } else {
            <ul class="flex flex-col gap-2">
                #[key(row.id)]
                for row in rows {
                    filter_item(
                        guild_id: guild_id,
                        cid: &cid,
                        filter_id: row.id,
                        pattern: row.pattern.as_str().to_owned()
                    )
                }
            </ul>
        }
        <form
            method="post"
            action=(form_action(guild_id, PAGE, CountingAction::AddFilter))
            data-pending=""
        >
            if let Some(message) = sent.summary() {
                form_summary(form: &add_form, message: message, outcome: "Not added")
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <input type="hidden" name="channel_id" value=(cid.as_str())>
            text_row(
                form: &add_form,
                name: "pattern",
                label: "Pattern",
                value: sent.value("pattern", ""),
                max_length: Some(200),
                error: sent.error("pattern")
            )
            <div class="form-actions">
                <button
                    type="submit"
                    class=(button_variants(ButtonVariant::Secondary, ButtonSize::Md))
                    data-pending-label="Adding\u{2026}"
                >
                    "Add filter"
                </button>
            </div>
        </form>
    }
    .boxed())
}
