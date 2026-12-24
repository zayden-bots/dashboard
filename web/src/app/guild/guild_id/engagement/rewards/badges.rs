use milestones::badges::{GuildBadge, MAX_NAME};
use profile::card::ink;
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, component, view};
use zayden_app::applications::Slot;

use super::{
    BADGE_FORM,
    BADGE_ROW_FORM,
    BADGES,
    PAGE,
    RewardAction,
    goal_help,
    paused_note,
    remove_row,
    stat_choices,
};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::data_table::{data_cell, data_row, data_table};
use crate::components::field_row::{Range, form_summary, select_row, text_row};
use crate::components::flash::flash;
use crate::components::icons::{Icon, icon};
use crate::engagement::rewards::RewardsPage;

const DEFAULT_COLOUR: &str = "#f59e0b";

/// The badge's name on its colour.
#[component]
async fn badge_name(cx: &Cx, saved: &GuildBadge) -> Result<impl View> {
    let style = format!(
        "background-color: #{:06x}; color: {}",
        saved.colour,
        ink(saved.colour.cast_unsigned())
    );

    Ok(view! {
        <span
            class="inline-block py-0.5 px-2 rounded-control font-medium"
            style=(style)
        >
            (saved.name.as_str())
        </span>
    })
}

#[component]
pub(super) async fn badges_section(
    cx: &Cx,
    guild_id: &str,
    bot: Slot,
    page: &RewardsPage,
    state: &PageState,
) -> Result<impl View> {
    let sent = state.sent(BADGE_FORM);
    let removed = state.sent(BADGE_ROW_FORM);
    let stats = stat_choices(page);

    Ok(view! {
        <section
            class="settings-section"
            id=(BADGES)
            aria-labelledby="rewards-badges-title"
        >
            <h2 class="label" id="rewards-badges-title">"Badges"</h2>
            <p class="page-lead">
                "Badges show on a member's profile card while they are at or above the goal. Only the highest badge for each goal type shows."
            </p>
            flash(notice: state.notice_for(BADGES))
            if let Some(message) = removed.summary() {
                form_summary(
                    form: BADGE_ROW_FORM,
                    message: message,
                    outcome: "Not removed"
                )
            }
            if page.badges.is_empty() {
                <p class="page-lead">"No badges yet."</p>
            } else {
                data_table(
                    caption: "Badges",
                    columns: &["Badge", "Goal", "Actions"],
                    #[key(saved.id)]
                    for saved in &page.badges {
                        let goal = page.goal(&saved.stat, saved.threshold);
                        let title = format!("Remove the {} badge?", saved.name);
                        data_row(
                            data_cell(
                                label: "Badge",
                                header: true,
                                badge_name(saved: saved)
                            )
                            data_cell(
                                label: "Goal",
                                (goal.as_str())
                                if let Some(pause) = page.stat_pause(&saved.stat) {
                                    paused_note(note: pause.note())
                                }
                            )
                            data_cell(
                                label: "Actions",
                                remove_row(
                                    guild_id: guild_id,
                                    bot: bot,
                                    action: RewardAction::RemoveBadge,
                                    id: saved.id,
                                    title: &title,
                                    description: "It no longer shows on profile cards."
                                )
                            )
                        )
                    }
                )
            }
            <form
                id=(BADGE_FORM)
                class="mt-6"
                method="post"
                action=(form_action(guild_id, PAGE, RewardAction::AddBadge))
                data-pending=""
                data-dirty-guard=""
            >
                if let Some(message) = sent.summary() {
                    form_summary(
                        form: BADGE_FORM,
                        message: message,
                        outcome: "Not added"
                    )
                }
                <input type="hidden" name="guild" value=(guild_id)>
                <input type="hidden" name="bot" value=(bot.as_str())>
                select_row(
                    form: BADGE_FORM,
                    name: "stat",
                    label: "What to reach",
                    selected: sent.value("stat", ""),
                    options: Ok(stats),
                    error: sent.error("stat"),
                    required: true
                )
                text_row(
                    form: BADGE_FORM,
                    name: "threshold",
                    label: "Goal",
                    value: sent.value("threshold", ""),
                    help: goal_help(page),
                    range: Some(Range { min: 1, max: None }),
                    error: sent.error("threshold")
                )
                text_row(
                    form: BADGE_FORM,
                    name: "name",
                    label: "Badge name",
                    value: sent.value("name", ""),
                    error: sent.error("name"),
                    max_length: Some(MAX_NAME),
                    required: true
                )
                text_row(
                    form: BADGE_FORM,
                    name: "colour",
                    label: "Colour",
                    value: sent.value("colour", DEFAULT_COLOUR),
                    input_type: "color",
                    error: sent.error("colour")
                )
                <div class="form-actions">
                    <button
                        type="submit"
                        class=(button_variants(ButtonVariant::Primary, ButtonSize::Md))
                        data-pending-label="Adding\u{2026}"
                    >
                        icon(name: Icon::Plus)
                        "Add badge"
                    </button>
                </div>
            </form>
        </section>
    }
    .boxed())
}
