use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, component, view};
use zayden_app::applications::Slot;

use super::{
    MILESTONE_FORM,
    MILESTONE_ROW_FORM,
    MILESTONES,
    PAGE,
    RewardAction,
    goal_help,
    has_flag_stat,
    paused_note,
    remove_row,
    role_name,
    role_row,
    stat_choices,
};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::data_table::{data_cell, data_row, data_table};
use crate::components::field_row::{
    Range,
    form_summary,
    select_row,
    text_row,
    toggle_row,
};
use crate::components::flash::flash;
use crate::components::icons::{Icon, icon};
use crate::engagement::rewards::RewardsPage;

fn wait_note(account_days: i16) -> String {
    let queued =
        "Members who already reached the goal get the role within a few minutes.";
    match account_days {
        0 => queued.to_owned(),
        1 => format!("{queued} Accounts younger than 1 day have to wait."),
        days => format!("{queued} Accounts younger than {days} days have to wait."),
    }
}

#[component]
pub(super) async fn milestones_section(
    cx: &Cx,
    guild_id: &str,
    bot: Slot,
    page: &RewardsPage,
    state: &PageState,
) -> Result<impl View> {
    let sent = state.sent(MILESTONE_FORM);
    let removed = state.sent(MILESTONE_ROW_FORM);
    let stats = stat_choices(page);

    Ok(view! {
        <section
            class="settings-section"
            id=(MILESTONES)
            aria-labelledby="rewards-milestones-title"
        >
            <h2 class="label" id="rewards-milestones-title">"Milestone roles"</h2>
            flash(notice: state.notice_for(MILESTONES))
            if let Some(message) = removed.summary() {
                form_summary(
                    form: MILESTONE_ROW_FORM,
                    message: message,
                    outcome: "Not removed"
                )
            }
            if page.milestones.is_empty() {
                <p class="page-lead">"No milestone roles yet."</p>
            } else {
                data_table(
                    caption: "Milestone roles",
                    columns: &["Goal", "Role", "Higher goal", "Actions"],
                    #[key(rule.id)]
                    for rule in &page.milestones {
                        let goal = page.goal(&rule.stat, rule.threshold);
                        let title = format!("Remove the milestone role for {goal}?");
                        data_row(
                            data_cell(
                                label: "Goal",
                                header: true,
                                (goal.as_str())
                                if let Some(pause) = page.stat_pause(&rule.stat) {
                                    paused_note(note: pause.note())
                                }
                            )
                            data_cell(
                                label: "Role",
                                role_name(page: page, role: rule.role_id)
                            )
                            data_cell(
                                label: "Higher goal",
                                (if rule.sticky { "Keeps it" } else { "Replaced" })
                            )
                            data_cell(
                                label: "Actions",
                                remove_row(
                                    guild_id: guild_id,
                                    bot: bot,
                                    action: RewardAction::RemoveMilestone,
                                    id: rule.id,
                                    title: &title,
                                    description: "Members lose the role this goal gave them."
                                )
                            )
                        )
                    }
                )
            }
            <form
                id=(MILESTONE_FORM)
                class="mt-6"
                method="post"
                action=(form_action(guild_id, PAGE, RewardAction::AddMilestone))
                data-pending=""
                data-dirty-guard=""
            >
                if let Some(message) = sent.summary() {
                    form_summary(
                        form: MILESTONE_FORM,
                        message: message,
                        outcome: "Not added"
                    )
                }
                <input type="hidden" name="guild" value=(guild_id)>
                <input type="hidden" name="bot" value=(bot.as_str())>
                select_row(
                    form: MILESTONE_FORM,
                    name: "stat",
                    label: "What to reach",
                    selected: sent.value("stat", ""),
                    options: Ok(stats),
                    error: sent.error("stat"),
                    required: true
                )
                text_row(
                    form: MILESTONE_FORM,
                    name: "threshold",
                    label: "Goal",
                    value: sent.value("threshold", ""),
                    help: goal_help(page),
                    range: Some(Range { min: 1, max: None }),
                    error: sent.error("threshold")
                )
                role_row(
                    page: page,
                    form: MILESTONE_FORM,
                    selected: sent.value("role_id", ""),
                    empty: "(not set)",
                    error: sent.error("role_id"),
                    required: true
                )
                toggle_row(
                    form: MILESTONE_FORM,
                    name: "sticky",
                    label: "Keep the role when a higher goal is reached",
                    value: sent.value("sticky", "true") == "true",
                    error: sent.error("sticky")
                )
                <p class="field-hint">(wait_note(page.min_account_days))</p>
                <div class="form-actions">
                    <button
                        type="submit"
                        class=(button_variants(ButtonVariant::Primary, ButtonSize::Md))
                        data-pending-label="Adding\u{2026}"
                    >
                        icon(name: Icon::Plus)
                        "Add milestone role"
                    </button>
                </div>
            </form>
            if has_flag_stat(page) {
                <p class="field-hint">
                    "The Verified role stays with members who leave and come back, even before they verify again."
                </p>
            }
        </section>
    }
    .boxed())
}
