mod deck;
mod settings;
mod trivia;

use std::str::FromStr;

use party::trivia::Period;
use party::{PromptKind, Rating};
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::not_found;
use topcoat::router::{page, path_param};
use topcoat::runtime::{PrefetchMode, link_attrs};
use topcoat::view::{View, ViewExt, component, view};
use zayden_app::applications::Slot;

use self::deck::deck_section;
use self::settings::{kinds_section, qotd_section};
use self::trivia::{tiers_section, trivia_board_section, trivia_settings_section};
use super::PARTY_TITLE;
use super::action::{FormAction, not_saved, page_href, path_segment};
use super::fields::{load_error, load_problem};
use super::header::page_header;
use super::state::{Done, PageState, rerender, settle};
use crate::app::guild::guild_id::guild_id;
use crate::components::empty_state::empty_state;
use crate::components::field_row::form_summary;
use crate::components::flash::flash;
use crate::components::tabs::{tabs_list, tabs_trigger};
use crate::engagement::EngagementError;
use crate::engagement::party::{
    KindsForm,
    PartyPage,
    PartySeat,
    PartyView,
    PromptForm,
    PromptRefForm,
    QotdForm,
    SeatForm,
    add_prompt,
    edit_prompt,
    load_party_page,
    qotd_off,
    replace_prompt,
    save_kinds,
    save_qotd,
    set_prompt_active,
    set_prompt_hidden,
    slot_rating,
};
use crate::engagement::trivia::{
    TierForm,
    TierRefForm,
    TriviaForm,
    add_tier,
    load_trivia_page,
    remove_tier,
    save_trivia,
};
use crate::guild::seat::overview_href;

path_param!(action);

const PAGE: &str = "party";
const TITLE: &str = "Party games";

const KINDS: &str = "party-kinds";
const QOTD: &str = "party-qotd";
const TRIVIA: &str = "party-trivia";
const DECK: &str = "party-deck";

const KINDS_FORM: &str = "party-kinds";
const QOTD_FORM: &str = "party-qotd";
const QOTD_OFF_FORM: &str = "party-qotd-off";
const TRIVIA_FORM: &str = "party-trivia";
const TIER_FORM: &str = "party-tier";
const TIER_ROW_FORM: &str = "party-tier-row";
const ADD_FORM: &str = "party-add";
const EDIT_FORM: &str = "party-edit";
const ROW_FORM: &str = "party-row";

#[derive(Clone, Copy, PartialEq, Eq)]
enum PartyAction {
    Kinds,
    Qotd,
    QotdOff,
    Trivia,
    AddTier,
    RemoveTier,
    Add,
    Edit,
    Replace,
    Hide,
    Unhide,
    Deactivate,
    Reactivate,
}

impl FormAction for PartyAction {
    const ALL: &'static [Self] = &[
        Self::Kinds,
        Self::Qotd,
        Self::QotdOff,
        Self::Trivia,
        Self::AddTier,
        Self::RemoveTier,
        Self::Add,
        Self::Edit,
        Self::Replace,
        Self::Hide,
        Self::Unhide,
        Self::Deactivate,
        Self::Reactivate,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Kinds => "save-kinds",
            Self::Qotd => "save-qotd",
            Self::QotdOff => "qotd-off",
            Self::Trivia => "save-trivia",
            Self::AddTier => "add-tier",
            Self::RemoveTier => "remove-tier",
            Self::Add => "add-prompt",
            Self::Edit => "edit-prompt",
            Self::Replace => "replace-prompt",
            Self::Hide => "hide-prompt",
            Self::Unhide => "unhide-prompt",
            Self::Deactivate => "deactivate-prompt",
            Self::Reactivate => "reactivate-prompt",
        }
    }
}

impl PartyAction {
    const fn form(self) -> &'static str {
        match self {
            Self::Kinds => KINDS_FORM,
            Self::Qotd => QOTD_FORM,
            Self::QotdOff => QOTD_OFF_FORM,
            Self::Trivia => TRIVIA_FORM,
            Self::AddTier => TIER_FORM,
            Self::RemoveTier => TIER_ROW_FORM,
            Self::Add => ADD_FORM,
            Self::Edit | Self::Replace => EDIT_FORM,
            Self::Hide | Self::Unhide | Self::Deactivate | Self::Reactivate => {
                ROW_FORM
            },
        }
    }

    const fn section(self) -> &'static str {
        match self {
            Self::Kinds => KINDS,
            Self::Qotd | Self::QotdOff => QOTD,
            Self::Trivia | Self::AddTier | Self::RemoveTier => TRIVIA,
            Self::Add
            | Self::Edit
            | Self::Replace
            | Self::Hide
            | Self::Unhide
            | Self::Deactivate
            | Self::Reactivate => DECK,
        }
    }

    const fn done(self) -> &'static str {
        match self {
            Self::Kinds => "Game types saved.",
            Self::Qotd => "Question of the day saved.",
            Self::QotdOff => "Question of the day turned off.",
            Self::Trivia => "Trivia settings saved.",
            Self::AddTier => "Tier saved.",
            Self::RemoveTier => "Tier removed.",
            Self::Add => {
                "Prompt added. It's live in this server and queued for review."
            },
            Self::Edit => "Prompt saved and queued for review.",
            Self::Replace => {
                "Your version now replaces the original in this server and is queued for review."
            },
            Self::Hide => "Prompt hidden in this server.",
            Self::Unhide => "Prompt shown again.",
            Self::Deactivate => "Prompt turned off.",
            Self::Reactivate => "Prompt turned back on.",
        }
    }
}

pub(in crate::app::guild::guild_id::engagement) fn action_names() -> Vec<&'static str>
{
    PartyAction::ALL.iter().map(|action| action.name()).collect()
}

const fn kind_label(kind: PromptKind) -> &'static str {
    match kind {
        PromptKind::Truth => "Truth",
        PromptKind::Dare => "Dare",
        PromptKind::Nhie => "Never have I ever",
        PromptKind::Wyr => "Would you rather",
        PromptKind::MostLikely => "Most likely to",
        PromptKind::Spin => "Spin the bottle",
        PromptKind::Trivia => "Trivia",
        PromptKind::Qotd => "Question of the day",
        PromptKind::EightBall => "Magic 8-ball",
        PromptKind::Joke => "Jokes",
        PromptKind::Boredom => "Boredom ideas",
        PromptKind::Fortune => "Fortunes",
        PromptKind::ShipLine => "Ship lines",
    }
}

fn parsed_view(pairs: &[(String, String)], with_edit: bool) -> Option<PartyView> {
    let field = |name: &str| {
        pairs.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    };
    let bot = Slot::from_str(field("bot")?.trim()).ok()?;
    let kind = field("kind")
        .and_then(|raw| PromptKind::from_str(raw).ok())
        .unwrap_or(PromptKind::Truth);
    let edit = if with_edit {
        field("id")
            .and_then(|raw| raw.trim().parse::<i64>().ok())
            .filter(|id| *id > 0)
    } else {
        None
    };

    Some(PartyView {
        bot,
        kind,
        page: 1,
        edit,
        trivia_period: Period::All,
        trivia_page: 0,
    })
}

#[page(with(Metadata::new().title(PARTY_TITLE)))]
pub(super) async fn show(cx: &Cx) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let party_view = PartyView::from_request(cx);
    let state = PageState::load(cx);

    Ok(view! {
        (state.status())
        party_page(guild_id: guild_id, party_view: party_view, state: &state)
    })
}

#[page(POST, with(Metadata::new().title(PARTY_TITLE)))]
pub(super) async fn legacy_submit(cx: &Cx) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    not_saved(cx, guild_id, PAGE)?;
    Ok(view! { "" })
}

#[page(POST "./{action}")]
pub(super) async fn submit(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let Some(action) = PartyAction::find(action(cx)) else {
        return Err(not_found().into());
    };
    let segment = path_segment(guild_id);
    let bare = page_href(guild_id, PAGE);
    let done_page = parsed_view(&pairs, false)
        .map_or_else(|| bare.clone(), |view| view.href(&segment));
    let retry = parsed_view(
        &pairs,
        matches!(action, PartyAction::Edit | PartyAction::Replace),
    )
    .map_or(bare, |view| view.href(&segment));
    let retry = retry.split_once('#').map_or(retry.as_str(), |(base, _)| base);

    let values = pairs.clone();
    let result = save(cx, action, guild_id, pairs).await;
    let failure = settle(cx, action.form(), values, result, &Done {
        page: done_page,
        section: Some(action.section()),
        message: action.done(),
    })?;
    Err::<(), _>(rerender(cx, retry, failure))?;
    Ok(view! { "" })
}

async fn save(
    cx: &Cx,
    action: PartyAction,
    guild_id: &str,
    pairs: Vec<(String, String)>,
) -> std::result::Result<(), EngagementError> {
    match action {
        PartyAction::Kinds => {
            let form = KindsForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_kinds(cx, &form).await
        },
        PartyAction::Qotd => {
            let form = QotdForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_qotd(cx, &form).await
        },
        PartyAction::QotdOff => {
            let form = SeatForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            qotd_off(cx, &form).await
        },
        PartyAction::Trivia => {
            let form = TriviaForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_trivia(cx, &form).await
        },
        PartyAction::AddTier => {
            let form = TierForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            add_tier(cx, &form).await
        },
        PartyAction::RemoveTier => {
            let form = TierRefForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            remove_tier(cx, &form).await
        },
        PartyAction::Add => {
            let form = PromptForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            add_prompt(cx, &form).await
        },
        PartyAction::Edit => {
            let form = PromptForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            edit_prompt(cx, &form).await
        },
        PartyAction::Replace => {
            let form = PromptForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            replace_prompt(cx, &form).await
        },
        PartyAction::Hide => {
            let form = PromptRefForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            set_prompt_hidden(cx, &form, true).await
        },
        PartyAction::Unhide => {
            let form = PromptRefForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            set_prompt_hidden(cx, &form, false).await
        },
        PartyAction::Deactivate => {
            let form = PromptRefForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            set_prompt_active(cx, &form, false).await
        },
        PartyAction::Reactivate => {
            let form = PromptRefForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            set_prompt_active(cx, &form, true).await
        },
    }
}

#[component]
async fn party_page(
    cx: &Cx,
    guild_id: &str,
    party_view: PartyView,
    state: &PageState,
) -> Result<impl View> {
    let data = match load_party_page(cx, guild_id, &party_view).await {
        Ok(page) => Ok(page),
        Err(error) => Err(error.redirect_unauthenticated()?),
    };
    let slot = data
        .as_ref()
        .ok()
        .and_then(|page| page.current.as_ref())
        .map_or(Slot::Zayden, |current| current.slot);
    let overview = overview_href(guild_id, slot);

    Ok(view! {
        <div class="page">
            page_header(
                guild_id: guild_id,
                title: TITLE,
                "Truth or dare, would you rather, trivia, question of the day and more. Each bot has its own settings and deck; changes reach the bot within a minute."
            )
            <p class="field-hint">
                "Turn the Party module on or off on the "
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
                        title: "Couldn't load party games",
                        message: &message,
                        actions: &actions
                    )
                }
                Ok(page) => party_body(
                    guild_id: guild_id,
                    party_view: party_view,
                    page: &page,
                    state: state
                ),
            }
        </div>
    }
    .boxed())
}

#[component]
async fn party_body(
    cx: &Cx,
    guild_id: &str,
    party_view: PartyView,
    page: &PartyPage,
    state: &PageState,
) -> Result<impl View> {
    let invite = format!("/invite?guild={}", path_segment(guild_id));
    let trivia = if page.current.is_some() {
        Some(match load_trivia_page(cx, guild_id, &party_view).await {
            Ok(trivia) => Ok(trivia),
            Err(error) => Err(error.redirect_unauthenticated()?),
        })
    } else {
        None
    };

    Ok(view! {
        if let (Some(current), Some(deck), Some(trivia)) =
            (&page.current, &page.deck, trivia)
        {
            seat_tabs(
                guild_id: guild_id,
                party_view: party_view,
                page: page,
                current: current
            )
            kinds_section(
                guild_id: guild_id,
                current: current,
                page: page,
                state: state
            )
            qotd_section(guild_id: guild_id, current: current, page: page, state: state)
            match trivia {
                Err(error) => {
                    let (message, actions) = load_problem(
                        guild_id,
                        &page_href(guild_id, PAGE),
                        &error,
                    );
                    load_error(
                        title: "Couldn't load trivia",
                        message: &message,
                        actions: &actions
                    )
                }
                Ok(trivia) => {
                    trivia_settings_section(
                        guild_id: guild_id,
                        current: current,
                        trivia: &trivia,
                        state: state
                    )
                    tiers_section(
                        guild_id: guild_id,
                        current: current,
                        trivia: &trivia,
                        state: state
                    )
                    trivia_board_section(
                        guild_id: guild_id,
                        party_view: party_view,
                        trivia: &trivia
                    )
                }
            }
            deck_section(
                guild_id: guild_id,
                current: current,
                deck: deck,
                party_view: party_view,
                state: state
            )
        } else {
            empty_state(
                title: "No party bot here yet",
                text: "Add Zayden (16+) or Maria (18+) to this server to set up party games.",
                action: Some("Add Zayden"),
                href: Some(&invite),
                external: true
            )
        }
    }
    .boxed())
}

#[component]
async fn seat_tabs(
    cx: &Cx,
    guild_id: &str,
    party_view: PartyView,
    page: &PartyPage,
    current: &PartySeat,
) -> Result<impl View> {
    let segment = path_segment(guild_id);

    Ok(view! {
        <nav aria-label="Bot">
            tabs_list(
                #[key(seat.slot.as_str())]
                for seat in &page.seats {
                    let href = PartyView {
                        bot: seat.slot,
                        kind: party_view.kind,
                        page: 1,
                        edit: None,
                        trivia_period: Period::All,
                        trivia_page: 0,
                    }.href(&segment);
                    let label = format!(
                        "{} \u{b7} {}",
                        seat.name,
                        if slot_rating(seat.slot) == Rating::Adult {
                            "18+"
                        } else {
                            "16+"
                        },
                    );
                    tabs_trigger(
                        active: seat.slot == current.slot,
                        attrs: link_attrs(cx, href, PrefetchMode::Intent),
                        (label.as_str())
                    )
                }
            )
        </nav>
    })
}
