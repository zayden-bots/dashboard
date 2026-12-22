use contracts::{Place, ScopeKind};
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, attributes, component, view};
use zayden_app::applications::Slot;

use super::{
    LIVE,
    LIVE_FORM,
    LIVE_ROW_FORM,
    PAGE,
    RewardAction,
    board_choices,
    channel_name,
    channel_row,
    paused_note,
    period_words,
    remove_row,
};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::data_table::{data_cell, data_row, data_table};
use crate::components::field_row::{
    describedby,
    field_id,
    field_row,
    form_summary,
    select_row,
};
use crate::components::flash::flash;
use crate::components::icons::{Icon, icon};
use crate::components::pickers::SelectOption;
use crate::components::select::select;
use crate::engagement::rewards::RewardsPage;

#[component]
pub(super) async fn live_section(
    cx: &Cx,
    guild_id: &str,
    bot: Slot,
    page: &RewardsPage,
    state: &PageState,
) -> Result<impl View> {
    let sent = state.sent(LIVE_FORM);
    let removed = state.sent(LIVE_ROW_FORM);
    let boards: Vec<SelectOption> = page
        .catalog
        .boards
        .iter()
        .flat_map(|(group, board)| board_choices(group, board))
        .collect();
    let by_channel = page
        .catalog
        .boards
        .iter()
        .any(|(_, board)| board.scopes.contains(&ScopeKind::Channel));
    let shows_id = field_id(LIVE_FORM, "scope");
    let shows_error = sent.error("scope");
    let global = sent.value("scope", "server") == ScopeKind::Global.as_str();

    Ok(view! {
        <section
            class="settings-section"
            id=(LIVE)
            aria-labelledby="rewards-live-title"
        >
            <h2 class="label" id="rewards-live-title">"Live boards"</h2>
            flash(notice: state.notice_for(LIVE))
            if let Some(message) = removed.summary() {
                form_summary(
                    form: LIVE_ROW_FORM,
                    message: message,
                    outcome: "Not removed"
                )
            }
            if page.live.is_empty() {
                <p class="page-lead">"No live boards yet."</p>
            } else {
                data_table(
                    caption: "Live boards",
                    columns: &["Board", "Shows", "Posted in", "Actions"],
                    #[key(post.id)]
                    for post in &page.live {
                        let board = format!(
                            "{} \u{b7} {}",
                            page.board_label(&post.board),
                            period_words(post.period),
                        );
                        let shows = match post.place {
                            Place::Server(_) => "This server".to_owned(),
                            Place::Global => "Global".to_owned(),
                            Place::Channel { channel, .. } => {
                                channel_name(page, channel.get().cast_signed())
                            },
                        };
                        let posted = channel_name(page, post.channel_id);
                        let title = format!("Remove the live board {board} in {posted}?");
                        data_row(
                            data_cell(
                                label: "Board",
                                header: true,
                                (board.as_str())
                                if let Some(pause) = page.board_pause(&post.board) {
                                    paused_note(note: pause.note())
                                }
                            )
                            data_cell(label: "Shows", (shows.as_str()))
                            data_cell(label: "Posted in", (posted.as_str()))
                            data_cell(
                                label: "Actions",
                                remove_row(
                                    guild_id: guild_id,
                                    bot: bot,
                                    action: RewardAction::RemoveLive,
                                    id: post.id,
                                    title: &title,
                                    description: "Zayden also deletes its message."
                                )
                            )
                        )
                    }
                )
            }
            <form
                id=(LIVE_FORM)
                class="mt-6"
                method="post"
                action=(form_action(guild_id, PAGE, RewardAction::AddLive))
                data-pending=""
                data-dirty-guard=""
            >
                if let Some(message) = sent.summary() {
                    form_summary(
                        form: LIVE_FORM,
                        message: message,
                        outcome: "Not added"
                    )
                }
                <input type="hidden" name="guild" value=(guild_id)>
                <input type="hidden" name="bot" value=(bot.as_str())>
                select_row(
                    form: LIVE_FORM,
                    name: "board",
                    label: "Board",
                    selected: sent.value("board", ""),
                    options: Ok(boards),
                    error: sent.error("board"),
                    required: true
                )
                field_row(
                    id: &shows_id,
                    label: "Shows",
                    error: shows_error,
                    select(
                        attrs: attributes! {
                            id=(shows_id.as_str())
                            name="scope"
                            aria-describedby=(describedby(
                                &shows_id,
                                false,
                                shows_error.is_some(),
                            ))
                            aria-invalid=(shows_error.map(|_| "true"))
                        },
                        <option value="server" selected=(!global)>"This server"</option>
                        <option value="global" selected=(global)>"Global"</option>
                    )
                )
                if by_channel {
                    channel_row(
                        page: page,
                        form: LIVE_FORM,
                        name: "scope_channel_id",
                        label: "Only one channel",
                        selected: sent.value("scope_channel_id", ""),
                        empty: "All channels",
                        error: sent.error("channel_id")
                    )
                } else {
                    <input type="hidden" name="scope_channel_id" value="">
                }
                channel_row(
                    page: page,
                    form: LIVE_FORM,
                    name: "target_channel_id",
                    label: "Post in",
                    selected: sent.value("target_channel_id", ""),
                    empty: "(not set)",
                    error: sent.error("target_channel_id"),
                    required: true
                )
                <p class="field-hint">
                    "Zayden keeps one message per board up to date, at most 3 per server. Removing a board also deletes its message."
                </p>
                <div class="form-actions">
                    <button
                        type="submit"
                        class=(button_variants(ButtonVariant::Primary, ButtonSize::Md))
                        data-pending-label="Adding\u{2026}"
                    >
                        icon(name: Icon::Plus)
                        "Add live board"
                    </button>
                </div>
            </form>
        </section>
    }
    .boxed())
}
