use contracts::{BoardPeriod, ScopeKind};
use leaderboard::announce::period_name;
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, component, view};
use zayden_app::applications::Slot;
use zayden_core::FormatNum;

use super::{
    PAGE,
    RewardAction,
    WINNER_FORM,
    WINNER_ROW_FORM,
    WINNERS,
    board_choices,
    channel_name,
    channel_row,
    paused_note,
    period_words,
    remove_row,
    role_name,
    role_row,
};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::data_table::{data_cell, data_row, data_table};
use crate::components::field_row::{Range, form_summary, select_row, text_row};
use crate::components::flash::flash;
use crate::components::icons::{Icon, icon};
use crate::components::pickers::SelectOption;
use crate::engagement::rewards::{PodiumRow, RewardsPage};

fn board_text(page: &RewardsPage, row: &PodiumRow) -> String {
    let rule = &row.rule;
    let board = format!(
        "{} \u{b7} {}",
        page.board_label(&rule.board),
        period_words(rule.period)
    );

    match rule.channel_id {
        Some(channel) => format!("{board} in {}", channel_name(page, channel)),
        None => board,
    }
}

fn winners_text(row: &PodiumRow) -> String {
    if row.rule.period == BoardPeriod::All {
        return "Follows the board".to_owned();
    }
    row.winners.as_ref().map_or_else(
        || "None yet".to_owned(),
        |winners| {
            let mut places: Vec<String> = winners
                .places
                .iter()
                .map(|(place, name, value)| {
                    format!("{place}. {name} ({})", value.format())
                })
                .collect();
            if winners.more > 0 {
                places.push(format!("{} more", winners.more));
            }
            format!(
                "{}: {}",
                period_name(row.rule.period, winners.start),
                places.join(", ")
            )
        },
    )
}

#[component]
pub(super) async fn winners_section(
    cx: &Cx,
    guild_id: &str,
    bot: Slot,
    page: &RewardsPage,
    state: &PageState,
) -> Result<impl View> {
    let sent = state.sent(WINNER_FORM);
    let removed = state.sent(WINNER_ROW_FORM);
    let ranked: Vec<_> =
        page.catalog.boards.iter().filter(|(_, board)| board.ranks_users).collect();
    let boards: Vec<SelectOption> = ranked
        .iter()
        .flat_map(|(group, board)| board_choices(group, board))
        .collect();
    let by_channel =
        ranked.iter().any(|(_, board)| board.scopes.contains(&ScopeKind::Channel));

    Ok(view! {
        <section
            class="settings-section"
            id=(WINNERS)
            aria-labelledby="rewards-winners-title"
        >
            <h2 class="label" id="rewards-winners-title">"Winners"</h2>
            flash(notice: state.notice_for(WINNERS))
            if let Some(message) = removed.summary() {
                form_summary(
                    form: WINNER_ROW_FORM,
                    message: message,
                    outcome: "Not removed"
                )
            }
            if page.podium.is_empty() {
                <p class="page-lead">"No winner rewards yet."</p>
            } else {
                data_table(
                    caption: "Winners",
                    columns: &[
                        "Board",
                        "Places",
                        "Role",
                        "Announced in",
                        "Last winners",
                        "Actions",
                    ],
                    #[key(row.rule.id)]
                    for row in &page.podium {
                        winner_row(guild_id: guild_id, bot: bot, page: page, row: row)
                    }
                )
            }
            <form
                id=(WINNER_FORM)
                class="mt-6"
                method="post"
                action=(form_action(guild_id, PAGE, RewardAction::AddPodium))
                data-pending=""
                data-dirty-guard=""
            >
                if let Some(message) = sent.summary() {
                    form_summary(
                        form: WINNER_FORM,
                        message: message,
                        outcome: "Not added"
                    )
                }
                <input type="hidden" name="guild" value=(guild_id)>
                <input type="hidden" name="bot" value=(bot.as_str())>
                select_row(
                    form: WINNER_FORM,
                    name: "board",
                    label: "Board",
                    selected: sent.value("board", ""),
                    options: Ok(boards),
                    error: sent.error("board").or_else(|| sent.error("scope")),
                    required: true
                )
                if by_channel {
                    channel_row(
                        page: page,
                        form: WINNER_FORM,
                        name: "channel_id",
                        label: "Only one channel",
                        selected: sent.value("channel_id", ""),
                        empty: "All channels",
                        error: sent.error("channel_id")
                    )
                } else {
                    <input type="hidden" name="channel_id" value="">
                }
                text_row(
                    form: WINNER_FORM,
                    name: "places",
                    label: "Places",
                    value: sent.value("places", "1"),
                    range: Some(Range { min: 1, max: Some(25) }),
                    error: sent.error("places"),
                    required: true
                )
                role_row(
                    page: page,
                    form: WINNER_FORM,
                    selected: sent.value("role_id", ""),
                    empty: "No role",
                    error: sent.error("role_id")
                )
                channel_row(
                    page: page,
                    form: WINNER_FORM,
                    name: "announce_channel_id",
                    label: "Announcement channel",
                    selected: sent.value("announce_channel_id", ""),
                    empty: "No announcement",
                    error: sent.error("announce_channel_id")
                )
                <p class="field-hint">
                    "Weeks end on Monday at 00:00 UTC, months on the first. The role moves to the new winners. An all-time role follows the board every 10 minutes."
                </p>
                <div class="form-actions">
                    <button
                        type="submit"
                        class=(button_variants(ButtonVariant::Primary, ButtonSize::Md))
                        data-pending-label="Adding\u{2026}"
                    >
                        icon(name: Icon::Plus)
                        "Add winner reward"
                    </button>
                </div>
            </form>
        </section>
    }
    .boxed())
}

#[component]
async fn winner_row(
    cx: &Cx,
    guild_id: &str,
    bot: Slot,
    page: &RewardsPage,
    row: &PodiumRow,
) -> Result<impl View> {
    let rule = &row.rule;
    let board = board_text(page, row);
    let announced = rule
        .announce_channel_id
        .map_or_else(|| "None".to_owned(), |channel| channel_name(page, channel));
    let winners = winners_text(row);
    let title = format!("Remove the winner reward for {board}?");
    let effect = if rule.role_id.is_some() {
        "Its winners lose the role."
    } else {
        "New winners are no longer announced."
    };

    Ok(view! {
        data_row(
            data_cell(
                label: "Board",
                header: true,
                <span class="whitespace-normal">(board.as_str())</span>
                if let Some(pause) = page.winner_pause(&rule.board) {
                    paused_note(note: pause.note())
                }
            )
            data_cell(label: "Places", numeric: true, (rule.places))
            data_cell(
                label: "Role",
                if let Some(role) = rule.role_id {
                    role_name(page: page, role: role)
                } else {
                    "None"
                }
            )
            data_cell(label: "Announced in", (announced.as_str()))
            data_cell(
                label: "Last winners",
                <span class="block min-w-40 whitespace-normal">(winners.as_str())</span>
            )
            data_cell(
                label: "Actions",
                remove_row(
                    guild_id: guild_id,
                    bot: bot,
                    action: RewardAction::RemovePodium,
                    id: rule.id,
                    title: &title,
                    description: effect
                )
            )
        )
    }
    .boxed())
}
