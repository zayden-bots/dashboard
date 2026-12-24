mod badges;
mod live;
mod milestones;
mod results;
mod winners;

use std::str::FromStr;

use contracts::{BoardDef, BoardPeriod};
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::not_found;
use topcoat::router::{page, path_param};
use topcoat::runtime::{PrefetchMode, link_attrs};
use topcoat::view::{View, ViewExt, component, view};
use zayden_app::applications::Slot;

use self::badges::badges_section;
use self::live::live_section;
use self::milestones::milestones_section;
use self::results::results_section;
use self::winners::winners_section;
use super::REWARDS_TITLE;
use super::action::{FormAction, form_action, page_href, path_segment};
use super::fields::{load_error, load_problem};
use super::header::page_header;
use super::state::{Done, PageState, rerender, settle};
use crate::app::guild::guild_id::guild_id;
use crate::auth::ChannelInfo;
use crate::components::badge::{BadgeVariant, badge};
use crate::components::confirm_dialog::confirm_dialog;
use crate::components::empty_state::empty_state;
use crate::components::field_row::{form_summary, select_row};
use crate::components::flash::flash;
use crate::components::pickers::{
    Channel,
    Role,
    SelectOption,
    channel_options,
    role_options,
};
use crate::components::tabs::{tabs_list, tabs_trigger};
use crate::engagement::rewards::{
    BadgeForm,
    BadgeRefForm,
    LiveForm,
    MilestoneForm,
    MilestoneRefForm,
    PodiumForm,
    PodiumRefForm,
    PostRefForm,
    ResultsForm,
    RewardsPage,
    add_badge,
    add_live,
    add_milestone,
    add_podium,
    board_name,
    load_rewards_page,
    remove_badge,
    remove_live,
    remove_milestone,
    remove_podium,
    save_results,
};
use crate::engagement::{EngagementError, TEXT_KINDS, channel_label, role_label};
use crate::guild::seat::{selected_slot, with_bot};

path_param!(action);

const PAGE: &str = "rewards";
const TITLE: &str = "Rewards";

const MILESTONES: &str = "rewards-milestones";
const BADGES: &str = "rewards-badges";
const WINNERS: &str = "rewards-winners";
const LIVE: &str = "rewards-live";
const RESULTS: &str = "rewards-results";

const MILESTONE_FORM: &str = "rewards-milestone-add";
const MILESTONE_ROW_FORM: &str = "rewards-milestone-row";
const BADGE_FORM: &str = "rewards-badge-add";
const BADGE_ROW_FORM: &str = "rewards-badge-row";
const WINNER_FORM: &str = "rewards-winner-add";
const WINNER_ROW_FORM: &str = "rewards-winner-row";
const LIVE_FORM: &str = "rewards-live-add";
const LIVE_ROW_FORM: &str = "rewards-live-row";
const RESULTS_FORM: &str = "rewards-results-save";

#[derive(Clone, Copy, PartialEq, Eq)]
enum RewardAction {
    AddMilestone,
    RemoveMilestone,
    AddBadge,
    RemoveBadge,
    AddPodium,
    RemovePodium,
    AddLive,
    RemoveLive,
    SaveResults,
}

impl FormAction for RewardAction {
    const ALL: &'static [Self] = &[
        Self::AddMilestone,
        Self::RemoveMilestone,
        Self::AddBadge,
        Self::RemoveBadge,
        Self::AddPodium,
        Self::RemovePodium,
        Self::AddLive,
        Self::RemoveLive,
        Self::SaveResults,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::AddMilestone => "add-milestone",
            Self::RemoveMilestone => "remove-milestone",
            Self::AddBadge => "add-badge",
            Self::RemoveBadge => "remove-badge",
            Self::AddPodium => "add-podium",
            Self::RemovePodium => "remove-podium",
            Self::AddLive => "add-live",
            Self::RemoveLive => "remove-live",
            Self::SaveResults => "save-results",
        }
    }
}

impl RewardAction {
    const fn form(self) -> &'static str {
        match self {
            Self::AddMilestone => MILESTONE_FORM,
            Self::RemoveMilestone => MILESTONE_ROW_FORM,
            Self::AddBadge => BADGE_FORM,
            Self::RemoveBadge => BADGE_ROW_FORM,
            Self::AddPodium => WINNER_FORM,
            Self::RemovePodium => WINNER_ROW_FORM,
            Self::AddLive => LIVE_FORM,
            Self::RemoveLive => LIVE_ROW_FORM,
            Self::SaveResults => RESULTS_FORM,
        }
    }

    const fn section(self) -> &'static str {
        match self {
            Self::AddMilestone | Self::RemoveMilestone => MILESTONES,
            Self::AddBadge | Self::RemoveBadge => BADGES,
            Self::AddPodium | Self::RemovePodium => WINNERS,
            Self::AddLive | Self::RemoveLive => LIVE,
            Self::SaveResults => RESULTS,
        }
    }

    const fn done(self) -> &'static str {
        match self {
            Self::AddMilestone => "Milestone role added.",
            Self::RemoveMilestone => "Milestone role removed.",
            Self::AddBadge => "Badge added.",
            Self::RemoveBadge => "Badge removed.",
            Self::AddPodium => "Winner reward added.",
            Self::RemovePodium => "Winner reward removed.",
            Self::AddLive => "Live board added.",
            Self::RemoveLive => "Live board removed.",
            Self::SaveResults => "Weekly results saved.",
        }
    }
}

pub(super) fn action_names() -> Vec<&'static str> {
    RewardAction::ALL.iter().map(|action| action.name()).collect()
}

const fn period_words(period: BoardPeriod) -> &'static str {
    match period {
        BoardPeriod::All => "all time",
        BoardPeriod::Week => "every week",
        BoardPeriod::Month => "every month",
    }
}

/// One option per period of the board.
fn board_choices(
    group: &str,
    board: &'static BoardDef,
) -> impl Iterator<Item = SelectOption> + use<> {
    let name = board_name(group, board);
    board.periods.iter().map(move |period| SelectOption {
        value: format!("{}:{}", board.key, period.as_str()),
        label: format!("{name} \u{b7} {}", period_words(*period)),
    })
}

/// Where the role rewards that other pages used to hold are set up now.
#[component]
pub(super) async fn rewards_hint(
    cx: &Cx,
    guild_id: &str,
    bot: Slot,
) -> Result<impl View> {
    let href = with_bot(page_href(guild_id, PAGE), bot);

    Ok(view! {
        <p class="field-hint">
            "Roles for top players and for reaching a score are on the "
            <a (link_attrs(cx, href, PrefetchMode::Intent))>"Rewards"</a>
            " page."
        </p>
    })
}

#[page(with(Metadata::new().title(REWARDS_TITLE)))]
pub(super) async fn show(cx: &Cx) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let bot = selected_slot(cx);
    let state = PageState::load(cx);

    Ok(view! {
        (state.status())
        rewards_page(guild_id: guild_id, bot: bot, state: &state)
    })
}

#[page(POST "./{action}")]
pub(super) async fn submit(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let Some(action) = RewardAction::find(action(cx)) else {
        return Err(not_found().into());
    };
    let bot = pairs
        .iter()
        .find(|(key, _)| key == "bot")
        .and_then(|(_, value)| Slot::from_str(value).ok())
        .unwrap_or(Slot::Zayden);
    let page = with_bot(page_href(guild_id, PAGE), bot);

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
    action: RewardAction,
    guild_id: &str,
    pairs: Vec<(String, String)>,
) -> std::result::Result<(), EngagementError> {
    match action {
        RewardAction::AddMilestone => {
            let form = MilestoneForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            add_milestone(cx, &form).await
        },
        RewardAction::RemoveMilestone => {
            let form = MilestoneRefForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            remove_milestone(cx, &form).await
        },
        RewardAction::AddBadge => {
            let form = BadgeForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            add_badge(cx, &form).await
        },
        RewardAction::RemoveBadge => {
            let form = BadgeRefForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            remove_badge(cx, &form).await
        },
        RewardAction::AddPodium => {
            let form = PodiumForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            add_podium(cx, &form).await
        },
        RewardAction::RemovePodium => {
            let form = PodiumRefForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            remove_podium(cx, &form).await
        },
        RewardAction::AddLive => {
            let form = LiveForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            add_live(cx, &form).await
        },
        RewardAction::RemoveLive => {
            let form = PostRefForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            remove_live(cx, &form).await
        },
        RewardAction::SaveResults => {
            let form = ResultsForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_results(cx, &form).await
        },
    }
}

#[component]
async fn rewards_page(
    cx: &Cx,
    guild_id: &str,
    bot: Slot,
    state: &PageState,
) -> Result<impl View> {
    let data = match load_rewards_page(cx, guild_id, bot).await {
        Ok(page) => Ok(page),
        Err(error) => Err(error.redirect_unauthenticated()?),
    };

    Ok(view! {
        <div class="page">
            page_header(
                guild_id: guild_id,
                title: TITLE,
                "Give roles for reaching a goal or topping a board, and keep boards posted in a channel."
            )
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
                        title: "Couldn't load rewards",
                        message: &message,
                        actions: &actions
                    )
                }
                Ok(page) => rewards_body(guild_id: guild_id, page: &page, state: state),
            }
        </div>
    }
    .boxed())
}

#[component]
async fn rewards_body(
    cx: &Cx,
    guild_id: &str,
    page: &RewardsPage,
    state: &PageState,
) -> Result<impl View> {
    let invite = format!("/invite?guild={}", path_segment(guild_id));

    Ok(view! {
        if let Some(current) = &page.current {
            if page.seats.len() > 1 {
                bot_tabs(guild_id: guild_id, page: page, current: current.slot)
            }
            milestones_section(
                guild_id: guild_id,
                bot: current.slot,
                page: page,
                state: state
            )
            badges_section(
                guild_id: guild_id,
                bot: current.slot,
                page: page,
                state: state
            )
            winners_section(
                guild_id: guild_id,
                bot: current.slot,
                page: page,
                state: state
            )
            live_section(guild_id: guild_id, bot: current.slot, page: page, state: state)
            if !page.payouts.is_empty() {
                results_section(
                    guild_id: guild_id,
                    bot: current.slot,
                    page: page,
                    state: state
                )
            }
        } else {
            empty_state(
                title: "No bot here yet",
                text: "Add Zayden to this server to set up rewards.",
                action: Some("Add Zayden"),
                href: Some(&invite),
                external: true
            )
        }
    }
    .boxed())
}

#[component]
async fn bot_tabs(
    cx: &Cx,
    guild_id: &str,
    page: &RewardsPage,
    current: Slot,
) -> Result<impl View> {
    Ok(view! {
        <nav aria-label="Bot">
            tabs_list(
                #[key(seat.slot.as_str())]
                for seat in &page.seats {
                    let href = with_bot(page_href(guild_id, PAGE), seat.slot);
                    tabs_trigger(
                        active: seat.slot == current,
                        attrs: link_attrs(cx, href, PrefetchMode::Intent),
                        (seat.name.as_str())
                    )
                }
            )
        </nav>
    })
}

fn stat_choices(page: &RewardsPage) -> Vec<SelectOption> {
    page.catalog
        .stats
        .iter()
        .map(|stat| SelectOption {
            value: stat.key.to_owned(),
            label: stat.label.to_owned(),
        })
        .collect()
}

fn has_flag_stat(page: &RewardsPage) -> bool {
    page.catalog.stats.iter().any(|stat| stat.flag)
}

fn goal_help(page: &RewardsPage) -> Option<&'static str> {
    has_flag_stat(page).then_some("Leave blank for Verified.")
}

fn channels_of(page: &RewardsPage) -> &[ChannelInfo] {
    page.channels.as_deref().unwrap_or_default()
}

fn channel_name(page: &RewardsPage, id: i64) -> String {
    channel_label(channels_of(page), &id.to_string())
}

fn text_channel_choices(
    page: &RewardsPage,
) -> std::result::Result<Vec<SelectOption>, String> {
    let channels: Vec<Channel> =
        channels_of(page).iter().map(Channel::from).collect();
    let listed =
        page.channels.as_ref().map(|_| channels.as_slice()).map_err(String::as_str);

    channel_options(listed, TEXT_KINDS)
}

fn role_choices(
    page: &RewardsPage,
) -> std::result::Result<Vec<SelectOption>, String> {
    let roles: Vec<Role> = page.roles.iter().flatten().map(Role::from).collect();
    let listed =
        page.roles.as_ref().map(|_| roles.as_slice()).map_err(String::as_str);

    role_options(listed)
}

#[component]
async fn channel_row(
    cx: &Cx,
    page: &RewardsPage,
    form: &str,
    name: &str,
    label: &str,
    selected: &str,
    empty: &str,
    #[default] error: Option<&str>,
    #[default] required: bool,
) -> Result<impl View> {
    let choices = text_channel_choices(page);

    Ok(view! {
        select_row(
            form: form,
            name: name,
            label: label,
            selected: selected,
            options: choices.as_ref().cloned().map_err(String::as_str),
            empty: empty,
            error: error,
            required: required
        )
    }
    .boxed())
}

#[component]
async fn role_row(
    cx: &Cx,
    page: &RewardsPage,
    form: &str,
    selected: &str,
    empty: &str,
    #[default] error: Option<&str>,
    #[default] required: bool,
) -> Result<impl View> {
    let choices = role_choices(page);

    Ok(view! {
        select_row(
            form: form,
            name: "role_id",
            label: "Role",
            selected: selected,
            options: choices.as_ref().cloned().map_err(String::as_str),
            empty: empty,
            error: error,
            required: required
        )
    }
    .boxed())
}

/// The role's name, with a warning when it can't be handed out any more.
#[component]
async fn role_name(cx: &Cx, page: &RewardsPage, role: i64) -> Result<impl View> {
    let id = role.to_string();
    let assignable = page.roles.as_deref().unwrap_or_default();
    let is_unsafe = page.unsafe_roles.iter().any(|found| found.id == id);
    let label = if is_unsafe {
        role_label(&page.unsafe_roles, &id)
    } else {
        role_label(assignable, &id)
    };
    let missing = page.roles.is_ok()
        && !is_unsafe
        && !assignable.iter().any(|found| found.id == id);

    Ok(view! {
        (label.as_str())
        if is_unsafe {
            <div class="mt-1">
                badge(
                    variant: BadgeVariant::Destructive,
                    "Not granted: this role has elevated permissions"
                )
            </div>
        }
        if missing {
            <div class="mt-1">
                badge(variant: BadgeVariant::Outline, "Role not found")
            </div>
        }
    }
    .boxed())
}

#[component]
async fn paused_note(cx: &Cx, note: &str) -> Result<impl View> {
    Ok(
        view! { <div class="mt-1">badge(variant: BadgeVariant::Outline, (note))</div> },
    )
}

/// The "Remove" button of one table row.
#[component]
async fn remove_row(
    cx: &Cx,
    guild_id: &str,
    bot: Slot,
    action: RewardAction,
    id: i64,
    title: &str,
    description: &str,
) -> Result<impl View> {
    let href = form_action(guild_id, PAGE, action);
    let label = title.trim_end_matches('?');

    Ok(view! {
        <form method="post" action=(href.as_str()) data-pending="">
            <input type="hidden" name="guild" value=(guild_id)>
            <input type="hidden" name="bot" value=(bot.as_str())>
            <input type="hidden" name="id" value=(id)>
            confirm_dialog(
                trigger: "Remove",
                title: title,
                description: Some(description),
                confirm: "Remove",
                trigger_label: Some(label)
            )
        </form>
    }
    .boxed())
}
