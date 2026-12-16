use counting::settings::ChannelConfig;
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, component, view};

use super::channel::role_choices;
use super::{CountingAction, PAGE, TIMEOUT_FORM, UNIQUE_ROLES_FORM};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::field_row::{Range, form_summary, select_row, text_row};
use crate::components::save_bar::save_bar;
use crate::engagement::counting::CountingPage;

#[component]
pub(super) async fn unique_roles_form(
    cx: &Cx,
    guild_id: &str,
    page: &CountingPage,
    config: &ChannelConfig,
    state: &PageState,
) -> Result<impl View> {
    let cid = config.channel_id.to_string();
    let form = format!("{UNIQUE_ROLES_FORM}-{cid}");
    let sent = state.sent_for_channel(UNIQUE_ROLES_FORM, config.channel_id);
    let last = config.last_counter_role_id.map_or_default(|id| id.to_string());
    let ruiner = config.ruiner_role_id.map_or_default(|id| id.to_string());

    Ok(view! {
        <h3 class="label">"Unique roles"</h3>
        <form
            method="post"
            action=(form_action(guild_id, PAGE, CountingAction::SaveUniqueRoles))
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
                name: "last_counter_role_id",
                label: "Last counter role",
                selected: sent.value("last_counter_role_id", &last),
                options: role_choices(page, &[]),
                empty: "(none)",
                help: Some("Moves to whoever counted last."),
                error: sent.error("role_id")
            )
            select_row(
                form: &form,
                name: "ruiner_role_id",
                label: "Ruiner role",
                selected: sent.value("ruiner_role_id", &ruiner),
                options: role_choices(page, &[]),
                empty: "(none)",
                help: Some("Moves to whoever ruined the count last.")
            )
            save_bar()
        </form>
    }
    .boxed())
}

#[component]
pub(super) async fn timeout_form(
    cx: &Cx,
    guild_id: &str,
    page: &CountingPage,
    config: &ChannelConfig,
    state: &PageState,
) -> Result<impl View> {
    let cid = config.channel_id.to_string();
    let form = format!("{TIMEOUT_FORM}-{cid}");
    let sent = state.sent_for_channel(TIMEOUT_FORM, config.channel_id);
    let (role, fails, window, minutes) = config.timeout.map_or_else(
        || (String::new(), "3".to_owned(), "1440".to_owned(), "60".to_owned()),
        |timeout| {
            (
                timeout.role_id.to_string(),
                timeout.fails.to_string(),
                (timeout.window_secs / 60).to_string(),
                (timeout.secs / 60).to_string(),
            )
        },
    );

    Ok(view! {
        <h3 class="label">"Timeout role"</h3>
        <form
            method="post"
            action=(form_action(guild_id, PAGE, CountingAction::SaveTimeoutRole))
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
                label: "Timeout role",
                selected: sent.value("role_id", &role),
                options: role_choices(page, &[]),
                empty: "(none)",
                help: Some("Given to a member who ruins the count too often."),
                error: sent.error("role_id")
            )
            text_row(
                form: &form,
                name: "fails",
                label: "Fails",
                value: sent.value("fails", &fails),
                range: Some(Range { min: 1, max: Some(50) }),
                error: sent.error("fails")
            )
            text_row(
                form: &form,
                name: "window_minutes",
                label: "Window (minutes)",
                value: sent.value("window_minutes", &window),
                range: Some(Range { min: 1, max: Some(43_200) })
            )
            text_row(
                form: &form,
                name: "minutes",
                label: "Role lasts (minutes)",
                value: sent.value("minutes", &minutes),
                range: Some(Range { min: 1, max: Some(43_200) })
            )
            save_bar()
        </form>
    }
    .boxed())
}
