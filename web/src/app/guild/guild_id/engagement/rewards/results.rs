use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, component, view};
use zayden_app::applications::Slot;

use super::{PAGE, RESULTS, RESULTS_FORM, RewardAction, channel_row};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::field_row::form_summary;
use crate::components::flash::flash;
use crate::components::save_bar::save_bar;
use crate::engagement::boards::Payout;
use crate::engagement::rewards::RewardsPage;

#[component]
pub(super) async fn results_section(
    cx: &Cx,
    guild_id: &str,
    bot: Slot,
    page: &RewardsPage,
    state: &PageState,
) -> Result<impl View> {
    Ok(view! {
        <section
            class="settings-section"
            id=(RESULTS)
            aria-labelledby="rewards-results-title"
        >
            <h2 class="label" id="rewards-results-title">"Weekly results"</h2>
            flash(notice: state.notice_for(RESULTS))
            #[key(payout.key)]
            for payout in page.payouts {
                payout_form(
                    guild_id: guild_id,
                    bot: bot,
                    page: page,
                    payout: payout,
                    state: state
                )
            }
        </section>
    }
    .boxed())
}

#[component]
async fn payout_form(
    cx: &Cx,
    guild_id: &str,
    bot: Slot,
    page: &RewardsPage,
    payout: &Payout,
    state: &PageState,
) -> Result<impl View> {
    // Every payout posts to the same action, so a failure belongs to one of them.
    let failed = state.sent(RESULTS_FORM);
    let sent = if failed.value("payout", "") == payout.key {
        failed
    } else {
        state.sent("")
    };
    let form = format!("rewards-results-{}", payout.key.replace('.', "-"));
    let stored = page
        .results
        .iter()
        .find(|post| post.payout == payout.key)
        .map_or_else(String::new, |post| post.channel_id.to_string());

    Ok(view! {
        <form
            id=(form.as_str())
            class="[&+form]:mt-6"
            method="post"
            action=(form_action(guild_id, PAGE, RewardAction::SaveResults))
            data-pending=""
            data-dirty-guard=""
        >
            if let Some(message) = sent.summary() {
                form_summary(form: &form, message: message)
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <input type="hidden" name="bot" value=(bot.as_str())>
            <input type="hidden" name="payout" value=(payout.key)>
            channel_row(
                page: page,
                form: &form,
                name: "results_channel_id",
                label: payout.label,
                selected: sent.value("results_channel_id", &stored),
                empty: "Off",
                error: sent.error("results_channel_id")
            )
            save_bar()
        </form>
    }
    .boxed())
}
