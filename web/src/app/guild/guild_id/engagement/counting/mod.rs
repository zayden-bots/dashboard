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

use self::settings::{channels_section, saves_section};
use super::COUNTING_TITLE;
use super::action::{FormAction, page_href, path_segment};
use super::fields::{load_error, load_problem};
use super::header::page_header;
use super::state::{Done, PageState, rerender, settle};
use crate::app::guild::guild_id::guild_id;
use crate::components::empty_state::empty_state;
use crate::components::field_row::form_summary;
use crate::components::flash::flash;
use crate::engagement::EngagementError;
use crate::engagement::counting::{
    add_counting_channel,
    load_counting_page,
    remove_counting_channel,
};
use crate::engagement::games::ChannelForm;
use crate::guild::seat::overview_href;

path_param!(action);

const PAGE: &str = "counting";
const TITLE: &str = "Counting";

const CHANNELS: &str = "counting-channels";
const SAVES: &str = "counting-saves";

const ADD_FORM: &str = "counting-add";
const REMOVE_FORM: &str = "counting-remove";

#[derive(Clone, Copy, PartialEq, Eq)]
enum CountingAction {
    AddChannel,
    RemoveChannel,
}

impl FormAction for CountingAction {
    const ALL: &'static [Self] = &[Self::AddChannel, Self::RemoveChannel];

    fn name(self) -> &'static str {
        match self {
            Self::AddChannel => "add-channel",
            Self::RemoveChannel => "remove-channel",
        }
    }
}

impl CountingAction {
    const fn form(self) -> &'static str {
        match self {
            Self::AddChannel => ADD_FORM,
            Self::RemoveChannel => REMOVE_FORM,
        }
    }

    const fn section(self) -> &'static str {
        match self {
            Self::AddChannel | Self::RemoveChannel => CHANNELS,
        }
    }

    const fn done(self) -> &'static str {
        match self {
            Self::AddChannel => "Counting channel added.",
            Self::RemoveChannel => "Counting channel removed.",
        }
    }
}

pub(in crate::app::guild::guild_id::engagement) fn action_names() -> Vec<&'static str>
{
    CountingAction::ALL.iter().map(|action| action.name()).collect()
}

#[page(with(Metadata::new().title(COUNTING_TITLE)))]
pub(super) async fn show(cx: &Cx) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let state = PageState::load(cx);

    Ok(view! {
        (state.status())
        counting_page(guild_id: guild_id, state: &state)
    })
}

#[page(POST "./{action}")]
pub(super) async fn submit(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let Some(action) = CountingAction::find(action(cx)) else {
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
    action: CountingAction,
    guild_id: &str,
    pairs: Vec<(String, String)>,
) -> std::result::Result<(), EngagementError> {
    match action {
        CountingAction::AddChannel => {
            let form = ChannelForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            add_counting_channel(cx, &form).await
        },
        CountingAction::RemoveChannel => {
            let form = ChannelForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            remove_counting_channel(cx, &form).await
        },
    }
}

#[component]
async fn counting_page(
    cx: &Cx,
    guild_id: &str,
    state: &PageState,
) -> Result<impl View> {
    let data = match load_counting_page(cx, guild_id).await {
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
                "Counting channels climb one number at a time. Members can count with sums like 2 x 3, earn saves, and see stats with /counting. Rules and fail roles are set with /counting-config."
            )
            <p class="field-hint">
                "Turn the Counting module on or off on the "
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
                        title: "Couldn't load counting settings",
                        message: &message,
                        actions: &actions
                    )
                }
                Ok(page) => {
                    if page.present {
                        channels_section(guild_id: guild_id, page: &page, state: state)
                        saves_section(page: &page)
                    } else {
                        if let Some(failure) = state.any_failure() {
                            form_summary(form: "page", message: failure)
                        }
                        empty_state(
                            title: "Zayden isn't here yet",
                            text: "Add Zayden to this server to set up counting.",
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
