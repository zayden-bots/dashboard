use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::not_found;
use topcoat::router::{page, path_param};
use topcoat::runtime::{PrefetchMode, link_attrs};
use topcoat::view::{View, ViewExt, attributes, component, suspense, view};

use super::LEVELS_TITLE;
use super::action::{FormAction, form_action, page_href, path_segment};
use super::fields::{load_error, load_problem};
use super::header::page_header;
use super::state::{Done, PageState, rerender, settle};
use crate::app::guild::guild_id::guild_id;
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::confirm_dialog::confirm_dialog;
use crate::components::data_table::{data_cell, data_row, data_table};
use crate::components::empty_state::empty_state;
use crate::components::field_row::{form_summary, select_row};
use crate::components::flash::flash;
use crate::components::pagination::{
    pagination,
    pagination_content,
    pagination_item,
    pagination_link,
    pagination_next,
    pagination_previous,
};
use crate::components::pickers::{Channel, channel_options};
use crate::components::shape_skeleton::{SkeletonShape, shape_skeleton};
use crate::components::tabs::{tabs_list, tabs_trigger};
use crate::engagement::levels::{
    BlockedChannelForm,
    BlockedChannelsView,
    add_blocked_channel,
    get_leaderboard,
    load_blocked_channels,
    remove_blocked_channel,
};
use crate::engagement::{
    EngagementError,
    GATE_KINDS,
    LeaderboardEntry,
    LeaderboardView,
    channel_label,
    unconfigured_channels,
};

path_param!(action);

const PAGE: &str = "levels";
const COLUMNS: &[&str] = &["Rank", "Member", "Level", "XP", "Messages"];
const BLOCKED_SECTION: &str = "no-xp-channels";
const ADD_BLOCKED: &str = "add-no-xp-channel";
const REMOVE_BLOCKED: &str = "remove-no-xp-channel";

#[derive(Clone, Copy, PartialEq, Eq)]
enum LevelsAction {
    AddBlocked,
    RemoveBlocked,
}

impl FormAction for LevelsAction {
    const ALL: &'static [Self] = &[Self::AddBlocked, Self::RemoveBlocked];

    fn name(self) -> &'static str {
        match self {
            Self::AddBlocked => "add-blocked-channel",
            Self::RemoveBlocked => "remove-blocked-channel",
        }
    }
}

impl LevelsAction {
    const fn form(self) -> &'static str {
        match self {
            Self::AddBlocked => ADD_BLOCKED,
            Self::RemoveBlocked => REMOVE_BLOCKED,
        }
    }

    const fn done(self) -> &'static str {
        match self {
            Self::AddBlocked => "Channel excluded from XP.",
            Self::RemoveBlocked => "Channel earns XP again.",
        }
    }
}

#[page(with(Metadata::new().title(LEVELS_TITLE)))]
pub(super) async fn levels(cx: &Cx) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let board = LeaderboardView::from_request(cx);
    let state = PageState::load(cx);

    Ok(view! {
        (state.status())
        levels_page(guild_id: guild_id, board: board, state: &state)
    })
}

#[page(POST "./{action}")]
pub(super) async fn submit(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let Some(action) = LevelsAction::find(action(cx)) else {
        return Err(not_found().into());
    };

    let page = page_href(guild_id, PAGE);
    let values = pairs.clone();
    let result = save(cx, action, guild_id, pairs).await;
    let failure = settle(cx, action.form(), values, result, &Done {
        page: page.clone(),
        section: Some(BLOCKED_SECTION),
        message: action.done(),
    })?;
    Err::<(), _>(rerender(cx, &page, failure))?;
    Ok(view! { "" })
}

async fn save(
    cx: &Cx,
    action: LevelsAction,
    guild_id: &str,
    pairs: Vec<(String, String)>,
) -> std::result::Result<(), EngagementError> {
    let form = BlockedChannelForm::from_pairs(pairs)?;
    form.ensure_path_guild(guild_id)?;
    match action {
        LevelsAction::AddBlocked => add_blocked_channel(cx, &form).await,
        LevelsAction::RemoveBlocked => remove_blocked_channel(cx, &form).await,
    }
}

#[component]
async fn levels_page(
    cx: &Cx,
    guild_id: &str,
    board: LeaderboardView,
    state: &PageState,
) -> Result<impl View> {
    Ok(view! {
        <div class="page">
            page_header(
                guild_id: guild_id,
                title: "Levels",
                "Message-XP rankings. Switch between this server and the global board, which adds up XP from every server."
            )
            flash(notice: state.top_notice())
            blocked_section(guild_id: guild_id, state: state)
            scope_switch(guild_id: guild_id, board: board)
            suspense(
                fallback: view! {
                    <div class="skeleton-list">
                        shape_skeleton(shape: SkeletonShape::Row, count: 10)
                    </div>
                },
                leaderboard(guild_id: guild_id, board: board)
            )
        </div>
    }
    .boxed())
}

#[component]
async fn blocked_section(
    cx: &Cx,
    guild_id: &str,
    state: &PageState,
) -> Result<impl View> {
    let data = match load_blocked_channels(cx, guild_id).await {
        Ok(view) => Ok(view),
        Err(error) => Err(error.redirect_unauthenticated()?),
    };

    Ok(view! {
        <section
            class="settings-section"
            id=(BLOCKED_SECTION)
            aria-labelledby="no-xp-channels-title"
        >
            <h2 class="label" id="no-xp-channels-title">"No-XP channels"</h2>
            <p class="page-lead">
                "Members earn no XP for messages in these channels or their threads. Changes reach the bot within a minute."
            </p>
            flash(notice: state.notice_for(BLOCKED_SECTION))
            match data {
                Err(error) => {
                    let (message, actions) = load_problem(
                        guild_id,
                        &page_href(guild_id, PAGE),
                        &error,
                    );
                    load_error(
                        title: "Couldn't load the no-XP channels",
                        message: &message,
                        actions: &actions
                    )
                }
                Ok(view) => blocked_body(guild_id: guild_id, view: &view, state: state),
            }
        </section>
    })
}

#[component]
async fn blocked_body(
    cx: &Cx,
    guild_id: &str,
    view: &BlockedChannelsView,
    state: &PageState,
) -> Result<impl View> {
    let added = state.sent(ADD_BLOCKED);
    let removed = state.sent(REMOVE_BLOCKED);
    let unblocked: Vec<Channel> =
        unconfigured_channels(&view.channels, &view.blocked)
            .iter()
            .map(Channel::from)
            .collect();
    let choices =
        channel_options(Ok(unblocked.as_slice()), GATE_KINDS).unwrap_or_default();

    Ok(view! {
        if let Some(message) = removed.summary() {
            form_summary(form: REMOVE_BLOCKED, message: message, outcome: "Not removed")
        }
        if view.blocked.is_empty() {
            <p class="page-lead">"No channels excluded: every channel earns XP."</p>
        } else {
            data_table(
                caption: "Channels that earn no XP",
                columns: &["Channel", "Action"],
                #[key(id.as_str())]
                for id in &view.blocked {
                    blocked_row(
                        guild_id: guild_id,
                        label: channel_label(&view.channels, id),
                        id: id
                    )
                }
            )
        }
        <form
            method="post"
            action=(form_action(guild_id, PAGE, LevelsAction::AddBlocked))
            data-pending=""
            data-dirty-guard=""
        >
            if let Some(message) = added.summary() {
                form_summary(form: ADD_BLOCKED, message: message, outcome: "Not added")
            }
            <input type="hidden" name="guild" value=(guild_id)>
            select_row(
                form: ADD_BLOCKED,
                name: "channel_id",
                label: "Exclude a channel",
                selected: added.value("channel_id", ""),
                options: Ok(choices),
                help: Some("A text, announcement or forum channel, or a whole category."),
                error: added.error("channel_id"),
                required: true
            )
            <div class="form-actions">
                <button
                    type="submit"
                    class=(button_variants(ButtonVariant::Secondary, ButtonSize::Md))
                    data-pending-label="Adding\u{2026}"
                >
                    "Exclude channel"
                </button>
            </div>
        </form>
    }
    .boxed())
}

#[component]
async fn blocked_row(
    cx: &Cx,
    guild_id: &str,
    label: String,
    id: &str,
) -> Result<impl View> {
    let action = form_action(guild_id, PAGE, LevelsAction::RemoveBlocked);
    let confirm_title = format!("Let {label} earn XP again?");
    let trigger_label = format!("Remove {label}");

    Ok(view! {
        data_row(
            data_cell(label: "Channel", header: true, (label.as_str()))
            data_cell(
                label: "Action",
                <form method="post" action=(action) data-pending="">
                    <input type="hidden" name="guild" value=(guild_id)>
                    <input type="hidden" name="channel_id" value=(id)>
                    confirm_dialog(
                        trigger: "Remove",
                        title: &confirm_title,
                        description: Some(
                            "Messages in this channel will earn XP again.",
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
async fn scope_switch(
    cx: &Cx,
    guild_id: &str,
    board: LeaderboardView,
) -> Result<impl View> {
    let segment = path_segment(guild_id);
    let server = LeaderboardView::with_scope(false).href(&segment);
    let global = LeaderboardView::with_scope(true).href(&segment);

    Ok(view! {
        <nav aria-label="Leaderboard">
            tabs_list(
                tabs_trigger(
                    active: !board.global,
                    attrs: link_attrs(cx, server, PrefetchMode::Intent),
                    "This server"
                )
                tabs_trigger(
                    active: board.global,
                    attrs: link_attrs(cx, global, PrefetchMode::Intent),
                    "Global"
                )
            )
        </nav>
    })
}

fn caption(board: LeaderboardView) -> String {
    let scope = if board.global { "Global" } else { "This server" };
    format!("{scope} leaderboard, page {}", board.page)
}

#[component]
async fn leaderboard(
    cx: &Cx,
    guild_id: &str,
    board: LeaderboardView,
) -> Result<impl View> {
    let page = get_leaderboard(cx, guild_id, board.global, board.page).await;
    let segment = path_segment(guild_id);
    let first = LeaderboardView { page: 1, ..board }.href(&segment);
    let caption = caption(board);

    Ok(view! {
        match page {
            Err(error) => {
                let (message, actions) = load_problem(
                    guild_id,
                    &board.href(&segment),
                    &error,
                );
                load_error(
                    title: "Couldn't load the leaderboard",
                    message: &message,
                    actions: &actions
                )
            }
            Ok(page) => {
                if page.entries.is_empty() {
                    if board.page > 1 {
                        empty_state(
                            title: "No one on this page",
                            text: board.empty_text(),
                            action: Some("Back to page 1"),
                            href: Some(&first)
                        )
                    } else {
                        empty_state(
                            title: "No one on the board yet",
                            text: board.empty_text()
                        )
                    }
                } else {
                    data_table(
                        caption: &caption,
                        columns: COLUMNS,
                        #[key(entry.rank)]
                        for entry in &page.entries {
                            entry_row(entry: entry)
                        }
                    )
                }
                if board.shows_pager(page.has_next) {
                    pager(guild_id: guild_id, board: board, has_next: page.has_next)
                }
            }
        }
    }
    .boxed())
}

#[component]
async fn entry_row(cx: &Cx, entry: &LeaderboardEntry) -> Result<impl View> {
    Ok(view! {
        data_row(
            data_cell(label: "Rank", numeric: true, (entry.rank))
            data_cell(
                label: "Member",
                header: true,
                match &entry.avatar {
                    Some(url) => <img
                        class="w-[32px] h-[32px] rounded-(--radius-full) object-cover shrink-0 bg-wash-2"
                        src=(url.as_str())
                        alt=""
                    >,
                    None => <span
                        class="w-[32px] h-[32px] rounded-(--radius-full) object-cover shrink-0 bg-line"
                    ></span>,
                }
                <span class="truncate font-semibold text-text">
                    (entry.name.as_str())
                </span>
            )
            data_cell(label: "Level", numeric: true, (entry.level))
            data_cell(label: "XP", numeric: true, (entry.xp))
            data_cell(label: "Messages", numeric: true, (entry.message_count))
        )
    })
}

#[component]
async fn pager(
    cx: &Cx,
    guild_id: &str,
    board: LeaderboardView,
    has_next: bool,
) -> Result<impl View> {
    let segment = path_segment(guild_id);
    let previous = board.previous().map(|view| view.href(&segment));
    let next = board.next(has_next).map(|view| view.href(&segment));
    let here = board.href(&segment);

    Ok(view! {
        pagination(
            attrs: attributes! { class="mt-5" },
            pagination_content(
                if let Some(href) = previous {
                    pagination_item(
                        pagination_previous(
                            attrs: link_attrs(cx, href, PrefetchMode::Intent)
                        )
                    )
                }
                pagination_item(
                    pagination_link(
                        active: true,
                        attrs: link_attrs(cx, here, PrefetchMode::Intent),
                        (board.page)
                    )
                )
                if let Some(href) = next {
                    pagination_item(
                        pagination_next(
                            attrs: link_attrs(cx, href, PrefetchMode::Intent)
                        )
                    )
                }
            )
        )
    })
}
