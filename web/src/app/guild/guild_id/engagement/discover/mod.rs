mod settings;

use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::not_found;
use topcoat::router::{page, path_param};
use topcoat::runtime::{PrefetchMode, link_attrs};
use topcoat::view::{View, ViewExt, component, view};
use zayden_app::applications::Slot;

use self::settings::{chess_section, freegames_section};
use super::DISCOVER_TITLE;
use super::action::{FormAction, page_href, path_segment};
use super::fields::{load_error, load_problem};
use super::header::page_header;
use super::state::{Done, PageState, rerender, settle};
use crate::app::guild::guild_id::guild_id;
use crate::components::empty_state::empty_state;
use crate::components::field_row::form_summary;
use crate::components::flash::flash;
use crate::engagement::EngagementError;
use crate::engagement::discover::{
    ChessForm,
    chess_off,
    freegames_off,
    load_discover_page,
    save_chess,
    save_freegames,
};
use crate::engagement::games::{ChannelForm, GuildForm};
use crate::guild::seat::overview_href;

path_param!(action);

const PAGE: &str = "discover";
const TITLE: &str = "Discover";

const CHESS: &str = "discover-chess";
const FREEGAMES: &str = "discover-freegames";

const CHESS_FORM: &str = "discover-chess";
const CHESS_OFF_FORM: &str = "discover-chess-off";
const FREEGAMES_FORM: &str = "discover-freegames";
const FREEGAMES_OFF_FORM: &str = "discover-freegames-off";

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiscoverAction {
    Chess,
    ChessOff,
    FreeGames,
    FreeGamesOff,
}

impl FormAction for DiscoverAction {
    const ALL: &'static [Self] =
        &[Self::Chess, Self::ChessOff, Self::FreeGames, Self::FreeGamesOff];

    fn name(self) -> &'static str {
        match self {
            Self::Chess => "save-chess",
            Self::ChessOff => "chess-off",
            Self::FreeGames => "save-freegames",
            Self::FreeGamesOff => "freegames-off",
        }
    }
}

impl DiscoverAction {
    const fn form(self) -> &'static str {
        match self {
            Self::Chess => CHESS_FORM,
            Self::ChessOff => CHESS_OFF_FORM,
            Self::FreeGames => FREEGAMES_FORM,
            Self::FreeGamesOff => FREEGAMES_OFF_FORM,
        }
    }

    const fn section(self) -> &'static str {
        match self {
            Self::Chess | Self::ChessOff => CHESS,
            Self::FreeGames | Self::FreeGamesOff => FREEGAMES,
        }
    }

    const fn done(self) -> &'static str {
        match self {
            Self::Chess => "Daily chess puzzle saved.",
            Self::ChessOff => "Daily chess puzzle turned off.",
            Self::FreeGames => "Free-games channel saved.",
            Self::FreeGamesOff => "Free-games posts turned off.",
        }
    }
}

pub(in crate::app::guild::guild_id::engagement) fn action_names() -> Vec<&'static str>
{
    DiscoverAction::ALL.iter().map(|action| action.name()).collect()
}

#[page(with(Metadata::new().title(DISCOVER_TITLE)))]
pub(super) async fn show(cx: &Cx) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let state = PageState::load(cx);

    Ok(view! {
        (state.status())
        discover_page(guild_id: guild_id, state: &state)
    })
}

#[page(POST "./{action}")]
pub(super) async fn submit(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let Some(action) = DiscoverAction::find(action(cx)) else {
        return Err(not_found().into());
    };
    let page = page_href(guild_id, PAGE);

    let values = pairs.clone();
    let result = save(cx, action, guild_id, pairs).await;
    let failure = settle(cx, action.form(), values, result, &Done {
        page: page.clone(),
        section: Some(action.section()),
        message: action.done(),
    })?;
    Err::<(), _>(rerender(cx, &page, failure))?;
    Ok(view! { "" })
}

async fn save(
    cx: &Cx,
    action: DiscoverAction,
    guild_id: &str,
    pairs: Vec<(String, String)>,
) -> std::result::Result<(), EngagementError> {
    match action {
        DiscoverAction::Chess => {
            let form = ChessForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_chess(cx, &form).await
        },
        DiscoverAction::ChessOff => {
            let form = GuildForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            chess_off(cx, &form).await
        },
        DiscoverAction::FreeGames => {
            let form = ChannelForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_freegames(cx, &form).await
        },
        DiscoverAction::FreeGamesOff => {
            let form = GuildForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            freegames_off(cx, &form).await
        },
    }
}

#[component]
async fn discover_page(
    cx: &Cx,
    guild_id: &str,
    state: &PageState,
) -> Result<impl View> {
    let data = match load_discover_page(cx, guild_id).await {
        Ok(page) => Ok(page),
        Err(error) => Err(error.redirect_unauthenticated()?),
    };
    let overview = overview_href(guild_id, Slot::Zayden);
    let invite = format!("/invite?guild={}", path_segment(guild_id));

    Ok(view! {
        <div class="page">
            page_header(
                guild_id: guild_id,
                title: TITLE,
                "A daily chess puzzle and free-game alerts. Changes reach Zayden within a minute."
            )
            <p class="field-hint">
                "Turn the Discover module on or off on the "
                <a (link_attrs(cx, overview.as_str(), PrefetchMode::Intent))>
                    "server overview"
                </a>
                "."
            </p>
            flash(notice: state.top_notice())
            match data {
                Err(error) => {
                    let (message, actions) = load_problem(
                        guild_id,
                        &page_href(guild_id, PAGE),
                        &error,
                    );
                    if let Some(failure) = state.any_failure() {
                        form_summary(form: "page", message: failure)
                    }
                    load_error(
                        title: "Couldn't load discover settings",
                        message: &message,
                        actions: &actions
                    )
                }
                Ok(page) => {
                    if page.present {
                        chess_section(guild_id: guild_id, page: &page, state: state)
                        freegames_section(guild_id: guild_id, page: &page, state: state)
                    } else {
                        if let Some(failure) = state.any_failure() {
                            form_summary(form: "page", message: failure)
                        }
                        empty_state(
                            title: "Zayden isn't here yet",
                            text: "Add Zayden to this server to set up Discover.",
                            action: Some("Add Zayden"),
                            href: Some(&invite),
                            external: true
                        )
                    }
                }
            }
        </div>
    }
    .boxed())
}
