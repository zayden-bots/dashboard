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

use self::settings::{counting_section, pie_section};
use super::ARCADE_TITLE;
use super::action::{FormAction, page_href, path_segment};
use super::fields::{load_error, load_problem};
use super::header::page_header;
use super::state::{Done, PageState, rerender, settle};
use crate::app::guild::guild_id::guild_id;
use crate::components::empty_state::empty_state;
use crate::components::field_row::form_summary;
use crate::components::flash::flash;
use crate::engagement::EngagementError;
use crate::engagement::arcade::{
    PieRateForm,
    add_pie_channel,
    counting_off,
    load_arcade_page,
    remove_pie_channel,
    save_counting,
    save_pie_rate,
};
use crate::engagement::games::{ChannelForm, GuildForm};
use crate::guild::seat::overview_href;

path_param!(action);

const PAGE: &str = "arcade";
const TITLE: &str = "Arcade";

const PIES: &str = "arcade-pies";
const COUNTING: &str = "arcade-counting";

const ADD_PIE_FORM: &str = "arcade-pie-add";
const REMOVE_PIE_FORM: &str = "arcade-pie-remove";
const RATE_FORM: &str = "arcade-rate";
const COUNTING_FORM: &str = "arcade-counting";
const COUNTING_OFF_FORM: &str = "arcade-counting-off";

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArcadeAction {
    AddPie,
    RemovePie,
    Rate,
    Counting,
    CountingOff,
}

impl FormAction for ArcadeAction {
    const ALL: &'static [Self] = &[
        Self::AddPie,
        Self::RemovePie,
        Self::Rate,
        Self::Counting,
        Self::CountingOff,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::AddPie => "add-pie",
            Self::RemovePie => "remove-pie",
            Self::Rate => "save-rate",
            Self::Counting => "save-counting",
            Self::CountingOff => "counting-off",
        }
    }
}

impl ArcadeAction {
    const fn form(self) -> &'static str {
        match self {
            Self::AddPie => ADD_PIE_FORM,
            Self::RemovePie => REMOVE_PIE_FORM,
            Self::Rate => RATE_FORM,
            Self::Counting => COUNTING_FORM,
            Self::CountingOff => COUNTING_OFF_FORM,
        }
    }

    const fn section(self) -> &'static str {
        match self {
            Self::AddPie | Self::RemovePie | Self::Rate => PIES,
            Self::Counting | Self::CountingOff => COUNTING,
        }
    }

    const fn done(self) -> &'static str {
        match self {
            Self::AddPie => "Pie channel added.",
            Self::RemovePie => "Pie channel removed.",
            Self::Rate => "Pie chance saved.",
            Self::Counting => "Counting channel saved.",
            Self::CountingOff => "Counting turned off.",
        }
    }
}

pub(in crate::app::guild::guild_id::engagement) fn action_names() -> Vec<&'static str>
{
    ArcadeAction::ALL.iter().map(|action| action.name()).collect()
}

#[page(with(Metadata::new().title(ARCADE_TITLE)))]
pub(super) async fn show(cx: &Cx) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let state = PageState::load(cx);

    Ok(view! {
        (state.status())
        arcade_page(guild_id: guild_id, state: &state)
    })
}

#[page(POST "./{action}")]
pub(super) async fn submit(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let Some(action) = ArcadeAction::find(action(cx)) else {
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
    action: ArcadeAction,
    guild_id: &str,
    pairs: Vec<(String, String)>,
) -> std::result::Result<(), EngagementError> {
    match action {
        ArcadeAction::AddPie => {
            let form = ChannelForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            add_pie_channel(cx, &form).await
        },
        ArcadeAction::RemovePie => {
            let form = ChannelForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            remove_pie_channel(cx, &form).await
        },
        ArcadeAction::Rate => {
            let form = PieRateForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_pie_rate(cx, &form).await
        },
        ArcadeAction::Counting => {
            let form = ChannelForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_counting(cx, &form).await
        },
        ArcadeAction::CountingOff => {
            let form = GuildForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            counting_off(cx, &form).await
        },
    }
}

#[component]
async fn arcade_page(
    cx: &Cx,
    guild_id: &str,
    state: &PageState,
) -> Result<impl View> {
    let data = match load_arcade_page(cx, guild_id).await {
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
                "Pie catching, counting and the arcade leaderboards. Changes reach Zayden within a minute."
            )
            <p class="field-hint">
                "Turn the Arcade module on or off on the "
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
                        title: "Couldn't load arcade settings",
                        message: &message,
                        actions: &actions
                    )
                }
                Ok(page) => {
                    if page.present {
                        pie_section(guild_id: guild_id, page: &page, state: state)
                        counting_section(guild_id: guild_id, page: &page, state: state)
                    } else {
                        if let Some(failure) = state.any_failure() {
                            form_summary(form: "page", message: failure)
                        }
                        empty_state(
                            title: "Zayden isn't here yet",
                            text: "Add Zayden to this server to set up the arcade.",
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
