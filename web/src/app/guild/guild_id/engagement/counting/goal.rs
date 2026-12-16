use counting::settings::ChannelConfig;
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, component, view};

use super::{CountingAction, GOAL_FORM, PAGE};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::field_row::{Range, form_summary, text_row};
use crate::components::save_bar::save_bar;

#[component]
pub(super) async fn goal_form(
    cx: &Cx,
    guild_id: &str,
    config: &ChannelConfig,
    state: &PageState,
) -> Result<impl View> {
    let cid = config.channel_id.to_string();
    let form = format!("{GOAL_FORM}-{cid}");
    let sent = state.sent_for_channel(GOAL_FORM, config.channel_id);
    let stored = config.goal.map_or_default(|goal| goal.to_string());

    Ok(view! {
        <h3 class="label">"Goal"</h3>
        <form
            method="post"
            action=(form_action(guild_id, PAGE, CountingAction::SaveGoal))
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
                name: "goal",
                label: "Goal",
                value: sent.value("goal", &stored),
                range: Some(Range { min: 1, max: None }),
                help: Some(
                    "Count number to reach. Empty clears it. It clears itself when reached.",
                ),
                error: sent.error("goal")
            )
            save_bar()
        </form>
    }
    .boxed())
}
