use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::{not_found, redirect_permanent};
use topcoat::router::request::uri;
use topcoat::router::{page, path_param};
use topcoat::view::{View, ViewExt, component, view};
use url::form_urlencoded;

use super::LEVELS_TITLE;
use super::action::{FormAction, form_action, page_href};
use super::fields::{load_error, load_problem};
use super::header::page_header;
use super::leaderboards::board_link;
use super::state::{Done, PageState, rerender, settle};
use crate::app::guild::guild_id::guild_id;
use crate::auth::admin_guild_id;
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::confirm_dialog::confirm_dialog;
use crate::components::data_table::{data_cell, data_row, data_table};
use crate::components::field_row::{form_summary, select_row};
use crate::components::flash::flash;
use crate::components::pickers::{Channel, channel_options};
use crate::engagement::levels::{
    BlockedChannelForm,
    BlockedChannelsView,
    add_blocked_channel,
    load_blocked_channels,
    remove_blocked_channel,
};
use crate::engagement::{
    BoardView,
    EngagementError,
    GATE_KINDS,
    channel_label,
    unconfigured_channels,
};
use crate::guild::seat::ZAYDEN_ONLY;

path_param!(action);

const PAGE: &str = "levels";
const BOARD: &str = "levels.xp";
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
    if let Some(href) = old_board_href(cx, guild_id).await {
        return Err(redirect_permanent(href).into());
    }
    let state = PageState::load(cx);

    Ok(view! {
        (state.status())
        levels_page(guild_id: guild_id, state: &state)
    })
}

/// Where an address of the board this page used to hold leads now. `None` for
/// anyone who may not see the board, so this page answers them.
async fn old_board_href(cx: &Cx, guild_id: &str) -> Option<String> {
    let query = uri(cx).query()?;
    form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| matches!(key.as_ref(), "scope" | "page"))?;
    admin_guild_id(cx, guild_id).await.ok()?;

    let asked = BoardView::parse(Some(query));
    Some(
        BoardView {
            board: Some(BOARD.to_owned()),
            scope: asked.scope,
            page: asked.page,
            ..BoardView::default()
        }
        .href(guild_id),
    )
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
    state: &PageState,
) -> Result<impl View> {
    Ok(view! {
        <div class="page">
            page_header(
                guild_id: guild_id,
                title: "Levels",
                "Members earn XP by chatting. Choose which channels don't count."
            )
            flash(notice: state.top_notice())
            board_link(
                guild_id: guild_id,
                board: BOARD,
                bot: ZAYDEN_ONLY,
                label: "See the levels leaderboard"
            )
            blocked_section(guild_id: guild_id, state: state)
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
