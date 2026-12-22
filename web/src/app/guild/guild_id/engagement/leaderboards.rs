use contracts::{BoardDef, BoardPeriod, ScopeKind};
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::page;
use topcoat::runtime::{PrefetchMode, link_attrs};
use topcoat::view::{
    SuspenseMode,
    View,
    ViewExt,
    attributes,
    component,
    suspense,
    view,
};
use zayden_app::applications::Slot;
use zayden_core::FormatNum;

use super::LEADERBOARDS_TITLE;
use super::fields::{load_error, load_problem};
use super::header::page_header;
use crate::app::guild::guild_id::guild_id;
use crate::components::data_table::{data_cell, data_row, data_table};
use crate::components::empty_state::empty_state;
use crate::components::pagination::{
    pagination,
    pagination_content,
    pagination_item,
    pagination_link,
    pagination_next,
    pagination_previous,
};
use crate::components::shape_skeleton::{SkeletonShape, shape_skeleton};
use crate::components::tabs::{tabs_list, tabs_trigger};
use crate::engagement::boards::{BoardRow, BoardsPage, SubjectKind, load_boards};
use crate::engagement::{BoardView, offered_scopes};
use crate::guild::seat::overview_href;

struct Tab {
    label: String,
    view: BoardView,
    active: bool,
}

const fn scope_label(scope: ScopeKind) -> &'static str {
    match scope {
        ScopeKind::Server => "This server",
        ScopeKind::Channel => "This channel",
        ScopeKind::Global => "Global",
    }
}

const fn period_label(period: BoardPeriod) -> &'static str {
    match period {
        BoardPeriod::All => "All time",
        BoardPeriod::Week => "This week",
        BoardPeriod::Month => "This month",
    }
}

fn capitalized(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[page(with(Metadata::new().title(LEADERBOARDS_TITLE)))]
pub(super) async fn leaderboards(cx: &Cx) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let asked = BoardView::from_request(cx);

    Ok(view! {
        <div class="page">
            page_header(
                guild_id: guild_id,
                title: "Leaderboards",
                "Who's on top, for every game and activity that keeps score."
            )
            suspense(
                fallback: view! {
                    <div class="skeleton-list">
                        shape_skeleton(shape: SkeletonShape::Row, count: 10)
                    </div>
                },
                // Streamed content stays hidden without JavaScript.
                mode: SuspenseMode::Wait,
                boards(guild_id: guild_id, asked: &asked)
            )
        </div>
    })
}

/// A link from another page to one board.
#[component]
pub(super) async fn board_link(
    cx: &Cx,
    guild_id: &str,
    board: &str,
    bot: Slot,
    label: &str,
) -> Result<impl View> {
    let href =
        BoardView { bot, board: Some(board.to_owned()), ..BoardView::default() }
            .href(guild_id);

    Ok(view! {
        <p class="field-hint">
            <a (link_attrs(cx, href, PrefetchMode::Intent))>(label)</a>
        </p>
    })
}

#[component]
async fn boards(cx: &Cx, guild_id: &str, asked: &BoardView) -> Result<impl View> {
    let data = match load_boards(cx, guild_id, asked).await {
        Ok(page) => Ok(page),
        Err(error) => Err(error.redirect_unauthenticated()?),
    };
    let overview = overview_href(guild_id, asked.bot);

    Ok(view! {
        match data {
            Err(error) => {
                let (message, actions) =
                    load_problem(guild_id, &asked.href(guild_id), &error);
                load_error(
                    title: "Couldn't load the leaderboard",
                    message: &message,
                    actions: &actions
                )
            }
            Ok(page) => {
                <div class="flex flex-col items-start gap-2 mb-5">
                    board_tabs(guild_id: guild_id, page: &page)
                </div>
                if let Some(board) = page.board {
                    board_table(guild_id: guild_id, page: &page, board: board)
                    if page.view.scope == ScopeKind::Global
                        && let Some(note) = board.note
                    {
                        <p class="field-hint">(note)</p>
                    }
                    if page.view.shows_pager(page.has_next) {
                        pager(guild_id: guild_id, page: &page)
                    }
                } else {
                    empty_state(
                        title: "No leaderboards here yet",
                        text: "Boards show up once the bot is in this server and something that keeps score is turned on.",
                        action: Some("Server overview"),
                        href: Some(&overview)
                    )
                }
            }
        }
    }
    .boxed())
}

#[component]
async fn board_tabs(
    cx: &Cx,
    guild_id: &str,
    page: &BoardsPage,
) -> Result<impl View> {
    let shown = &page.view;
    let bots: Vec<Tab> = page
        .bots
        .iter()
        .map(|bot| Tab {
            label: bot.name.clone(),
            view: bot.view.first(),
            active: bot.slot == shown.bot,
        })
        .collect();
    let elsewhere = bots.iter().any(|tab| !tab.active);
    let current = |board: &BoardDef| shown.board.as_deref() == Some(board.key);
    let groups: Vec<Tab> = page
        .groups
        .iter()
        .filter_map(|group| {
            Some(Tab {
                label: capitalized(group.name),
                view: shown.on_board(group.boards.first()?),
                active: group.boards.iter().any(current),
            })
        })
        .collect();
    let boards: Vec<Tab> = page
        .groups
        .iter()
        .find(|group| group.boards.iter().any(current))
        .map_or_default(|group| {
            group
                .boards
                .iter()
                .map(|board| Tab {
                    label: board.label.to_owned(),
                    view: shown.on_board(board),
                    active: current(board),
                })
                .collect()
        });
    let scopes: Vec<Tab> = page
        .board
        .map_or_default(offered_scopes)
        .into_iter()
        .map(|scope| Tab {
            label: scope_label(scope).to_owned(),
            view: shown.with_scope(scope),
            active: scope == shown.scope,
        })
        .collect();
    let periods: Vec<Tab> = page.board.map_or_default(|board| {
        board
            .periods
            .iter()
            .map(|period| Tab {
                label: period_label(*period).to_owned(),
                view: shown.with_period(*period),
                active: *period == shown.period,
            })
            .collect()
    });

    Ok(view! {
        if elsewhere {
            tab_row(guild_id: guild_id, label: "Bot", tabs: &bots)
        }
        if !groups.is_empty() {
            tab_row(guild_id: guild_id, label: "Leaderboard", tabs: &groups)
        }
        if boards.len() > 1 {
            tab_row(guild_id: guild_id, label: "Board", tabs: &boards)
        }
        if scopes.len() > 1 {
            tab_row(guild_id: guild_id, label: "Scope", tabs: &scopes)
        }
        if periods.len() > 1 {
            tab_row(guild_id: guild_id, label: "Period", tabs: &periods)
        }
    }
    .boxed())
}

#[component]
async fn tab_row(
    cx: &Cx,
    guild_id: &str,
    label: &str,
    tabs: &[Tab],
) -> Result<impl View> {
    Ok(view! {
        <nav aria-label=(label)>
            tabs_list(
                attrs: attributes! { class="flex-wrap" },
                #[key(index)]
                for (index, tab) in tabs.iter().enumerate() {
                    tabs_trigger(
                        active: tab.active,
                        attrs: link_attrs(
                            cx,
                            tab.view.href(guild_id),
                            PrefetchMode::Intent,
                        ),
                        (tab.label.as_str())
                    )
                }
            )
        </nav>
    })
}

fn caption(page: &BoardsPage, board: &BoardDef) -> String {
    let view = &page.view;
    let period = match view.period {
        BoardPeriod::All => String::new(),
        BoardPeriod::Week | BoardPeriod::Month => {
            format!(" \u{b7} {}", period_label(view.period))
        },
    };

    format!(
        "{} \u{b7} {}{period}, page {}",
        board.label,
        scope_label(view.scope),
        view.page
    )
}

#[component]
async fn board_table(
    cx: &Cx,
    guild_id: &str,
    page: &BoardsPage,
    board: &BoardDef,
) -> Result<impl View> {
    let first = page.view.first().href(guild_id);
    let caption = caption(page, board);

    Ok(view! {
        if let Some(top) = page.rows.first() {
            let columns: Vec<&str> = ["Rank", top.subject.label(), board.value_label]
                .into_iter()
                .chain(board.extra.iter().copied())
                .collect();
            data_table(
                caption: &caption,
                columns: &columns,
                #[key(row.rank)]
                for row in &page.rows {
                    board_row(board: board, row: row)
                }
            )
        } else if page.view.page > 1 {
            empty_state(
                title: "No one on this page",
                text: "No more entries on this page.",
                action: Some("Back to page 1"),
                href: Some(&first)
            )
        } else {
            empty_state(title: "No one on the board yet", text: board.empty)
        }
    }
    .boxed())
}

#[component]
async fn board_row(cx: &Cx, board: &BoardDef, row: &BoardRow) -> Result<impl View> {
    let shown = row
        .text
        .clone()
        .unwrap_or_else(|| format!("{}{}", board.prefix, row.value.format()));
    let value = format!("{shown}{}", if row.live { " (live)" } else { "" });

    Ok(view! {
        data_row(
            data_cell(label: "Rank", numeric: true, (row.rank))
            data_cell(
                label: row.subject.label(),
                header: true,
                match (&row.avatar, row.subject) {
                    (Some(url), _) => <img
                        class="w-[32px] h-[32px] rounded-(--radius-full) object-cover shrink-0 bg-wash-2"
                        src=(url.as_str())
                        alt=""
                    >,
                    (None, SubjectKind::Member) => <span
                        class="w-[32px] h-[32px] rounded-(--radius-full) object-cover shrink-0 bg-line"
                    ></span>,
                    (None, SubjectKind::Channel | SubjectKind::Server) => "",
                }
                <span class="truncate font-semibold text-text">
                    (row.label.as_str())
                </span>
            )
            data_cell(label: board.value_label, numeric: true, (value.as_str()))
            #[key(*name)]
            for (name, value) in board.extra.iter().zip(&row.extra) {
                data_cell(label: name, numeric: true, (value.format()))
            }
        )
    })
}

#[component]
async fn pager(cx: &Cx, guild_id: &str, page: &BoardsPage) -> Result<impl View> {
    let shown = &page.view;
    let previous = shown.previous().map(|view| view.href(guild_id));
    let next = shown.next(page.has_next).map(|view| view.href(guild_id));
    let here = shown.href(guild_id);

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
                        (shown.page)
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
