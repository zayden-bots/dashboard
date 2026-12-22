mod automation;
mod channel;
mod extras;
mod filters;
mod goal;
mod history;
mod roles;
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

use self::channel::channel_panel;
use self::extras::help_section;
use self::settings::{channels_section, saves_section};
use super::COUNTING_TITLE;
use super::action::{FormAction, page_href, path_segment};
use super::fields::{load_error, load_problem};
use super::header::page_header;
use super::leaderboards::board_link;
use super::state::{Done, PageState, rerender, settle};
use crate::app::guild::guild_id::guild_id;
use crate::components::empty_state::empty_state;
use crate::components::field_row::form_summary;
use crate::components::flash::flash;
use crate::engagement::EngagementError;
use crate::engagement::counting::{
    AddAutomationForm,
    AddPositionRoleForm,
    BypassForm,
    CapForm,
    CountForm,
    FailRoleForm,
    FilterForm,
    GoalForm,
    LiveboardForm,
    ModeForm,
    RemoveAutomationForm,
    RemoveFilterForm,
    RemovePositionRoleForm,
    RulesForm,
    TimeoutForm,
    UniqueRolesForm,
    UnlockForm,
    WebhookForm,
    add_counting_automation,
    add_counting_bypass,
    add_counting_channel,
    add_counting_filter,
    add_counting_position_role,
    load_counting_page,
    remove_counting_automation,
    remove_counting_bypass,
    remove_counting_channel,
    remove_counting_filter,
    remove_counting_position_role,
    save_counting_cap,
    save_counting_fail_role,
    save_counting_goal,
    save_counting_liveboard,
    save_counting_mode,
    save_counting_rules,
    save_counting_timeout_role,
    save_counting_unique_roles,
    save_counting_webhook,
    set_counting_count,
    unlock_counting_channel,
};
use crate::engagement::games::ChannelForm;
use crate::guild::seat::overview_href;

path_param!(action);

const PAGE: &str = "counting";
const TITLE: &str = "Counting";
const BOARD: &str = "counting.users";

const CHANNELS: &str = "counting-channels";
const SAVES: &str = "counting-saves";
const HELP: &str = "counting-math";

const ADD_FORM: &str = "counting-add";
const REMOVE_FORM: &str = "counting-remove";
const RULES_FORM: &str = "counting-rules";
const MODE_FORM: &str = "counting-mode";
const COUNT_FORM: &str = "counting-count";
const FAIL_ROLE_FORM: &str = "counting-fail-role";
const BYPASS_ADD_FORM: &str = "counting-bypass-add";
const BYPASS_REMOVE_FORM: &str = "counting-bypass-remove";
const WEBHOOK_FORM: &str = "counting-webhook";
const CAP_FORM: &str = "counting-cap";
const GOAL_FORM: &str = "counting-goal";
const UNIQUE_ROLES_FORM: &str = "counting-unique-roles";
const TIMEOUT_FORM: &str = "counting-timeout";
const AUTOMATION_ADD_FORM: &str = "counting-automation-add";
const AUTOMATION_REMOVE_FORM: &str = "counting-automation-remove";
const POSITION_ADD_FORM: &str = "counting-position-add";
const POSITION_REMOVE_FORM: &str = "counting-position-remove";
const LIVEBOARD_FORM: &str = "counting-liveboard";
const FILTER_ADD_FORM: &str = "counting-filter-add";
const FILTER_REMOVE_FORM: &str = "counting-filter-remove";
const UNLOCK_FORM: &str = "counting-unlock";

const CHANNEL_FORMS: &[&str] = &[
    RULES_FORM,
    MODE_FORM,
    COUNT_FORM,
    FAIL_ROLE_FORM,
    BYPASS_ADD_FORM,
    BYPASS_REMOVE_FORM,
    WEBHOOK_FORM,
    GOAL_FORM,
    UNIQUE_ROLES_FORM,
    TIMEOUT_FORM,
    AUTOMATION_ADD_FORM,
    AUTOMATION_REMOVE_FORM,
    POSITION_ADD_FORM,
    POSITION_REMOVE_FORM,
    LIVEBOARD_FORM,
    FILTER_ADD_FORM,
    FILTER_REMOVE_FORM,
    UNLOCK_FORM,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum CountingAction {
    AddChannel,
    RemoveChannel,
    SaveRules,
    SaveMode,
    SetCount,
    SaveFailRole,
    AddBypass,
    RemoveBypass,
    SaveWebhook,
    SaveCap,
    SaveGoal,
    SaveUniqueRoles,
    SaveTimeoutRole,
    AddAutomation,
    RemoveAutomation,
    AddPositionRole,
    RemovePositionRole,
    SaveLiveboard,
    AddFilter,
    RemoveFilter,
    UnlockChannel,
}

impl FormAction for CountingAction {
    const ALL: &'static [Self] = &[
        Self::AddChannel,
        Self::RemoveChannel,
        Self::SaveRules,
        Self::SaveMode,
        Self::SetCount,
        Self::SaveFailRole,
        Self::AddBypass,
        Self::RemoveBypass,
        Self::SaveWebhook,
        Self::SaveCap,
        Self::SaveGoal,
        Self::SaveUniqueRoles,
        Self::SaveTimeoutRole,
        Self::AddAutomation,
        Self::RemoveAutomation,
        Self::AddPositionRole,
        Self::RemovePositionRole,
        Self::SaveLiveboard,
        Self::AddFilter,
        Self::RemoveFilter,
        Self::UnlockChannel,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::AddChannel => "add-channel",
            Self::RemoveChannel => "remove-channel",
            Self::SaveRules => "save-rules",
            Self::SaveMode => "save-mode",
            Self::SetCount => "set-count",
            Self::SaveFailRole => "save-fail-role",
            Self::AddBypass => "add-bypass",
            Self::RemoveBypass => "remove-bypass",
            Self::SaveWebhook => "save-webhook",
            Self::SaveCap => "save-cap",
            Self::SaveGoal => "save-goal",
            Self::SaveUniqueRoles => "save-unique-roles",
            Self::SaveTimeoutRole => "save-timeout-role",
            Self::AddAutomation => "add-automation",
            Self::RemoveAutomation => "remove-automation",
            Self::AddPositionRole => "add-position-role",
            Self::RemovePositionRole => "remove-position-role",
            Self::SaveLiveboard => "save-liveboard",
            Self::AddFilter => "add-filter",
            Self::RemoveFilter => "remove-filter",
            Self::UnlockChannel => "unlock-channel",
        }
    }
}

fn channel_section(channel_id: i64) -> String {
    format!("counting-channel-{channel_id}")
}

impl CountingAction {
    const fn form(self) -> &'static str {
        match self {
            Self::AddChannel => ADD_FORM,
            Self::RemoveChannel => REMOVE_FORM,
            Self::SaveRules => RULES_FORM,
            Self::SaveMode => MODE_FORM,
            Self::SetCount => COUNT_FORM,
            Self::SaveFailRole => FAIL_ROLE_FORM,
            Self::AddBypass => BYPASS_ADD_FORM,
            Self::RemoveBypass => BYPASS_REMOVE_FORM,
            Self::SaveWebhook => WEBHOOK_FORM,
            Self::SaveCap => CAP_FORM,
            Self::SaveGoal => GOAL_FORM,
            Self::SaveUniqueRoles => UNIQUE_ROLES_FORM,
            Self::SaveTimeoutRole => TIMEOUT_FORM,
            Self::AddAutomation => AUTOMATION_ADD_FORM,
            Self::RemoveAutomation => AUTOMATION_REMOVE_FORM,
            Self::AddPositionRole => POSITION_ADD_FORM,
            Self::RemovePositionRole => POSITION_REMOVE_FORM,
            Self::SaveLiveboard => LIVEBOARD_FORM,
            Self::AddFilter => FILTER_ADD_FORM,
            Self::RemoveFilter => FILTER_REMOVE_FORM,
            Self::UnlockChannel => UNLOCK_FORM,
        }
    }

    fn section(self, pairs: &[(String, String)]) -> String {
        match self {
            Self::AddChannel | Self::RemoveChannel => CHANNELS.to_owned(),
            Self::SaveCap => SAVES.to_owned(),
            Self::SaveRules
            | Self::SaveMode
            | Self::SetCount
            | Self::SaveFailRole
            | Self::AddBypass
            | Self::RemoveBypass
            | Self::SaveWebhook
            | Self::SaveGoal
            | Self::SaveUniqueRoles
            | Self::SaveTimeoutRole
            | Self::AddAutomation
            | Self::RemoveAutomation
            | Self::AddPositionRole
            | Self::RemovePositionRole
            | Self::SaveLiveboard
            | Self::AddFilter
            | Self::RemoveFilter
            | Self::UnlockChannel => pairs
                .iter()
                .find(|(name, _)| name == "channel_id")
                .and_then(|(_, id)| id.trim().parse::<i64>().ok())
                .map_or_else(|| CHANNELS.to_owned(), channel_section),
        }
    }

    const fn done(self) -> &'static str {
        match self {
            Self::AddChannel => "Counting channel added.",
            Self::RemoveChannel => "Counting channel removed.",
            Self::SaveRules => "Rules saved.",
            Self::SaveMode => "Mode saved.",
            Self::SetCount => "Count set.",
            Self::SaveFailRole => "Fail role saved.",
            Self::AddBypass => "Bypass role added.",
            Self::RemoveBypass => "Bypass role removed.",
            Self::SaveWebhook => "Webhook setting saved.",
            Self::SaveCap => "Save cap saved.",
            Self::SaveGoal => "Goal saved.",
            Self::SaveUniqueRoles => "Roles saved.",
            Self::SaveTimeoutRole => "Timeout role saved.",
            Self::AddAutomation => "Automation added.",
            Self::RemoveAutomation => "Automation removed.",
            Self::AddPositionRole => "Position role added.",
            Self::RemovePositionRole => "Position role removed.",
            Self::SaveLiveboard => "Liveboard saved. It appears within a minute.",
            Self::AddFilter => "Filter added. It applies within a minute.",
            Self::RemoveFilter => "Filter removed.",
            Self::UnlockChannel => "Channel unlocked, if it was locked.",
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
    let section = action.section(&pairs);
    let result = save(cx, action, guild_id, pairs).await;
    let failure = settle(cx, action.form(), values, result, &Done {
        page: page.clone(),
        section: Some(section.as_str()),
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
        CountingAction::SaveRules => {
            let form = RulesForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_counting_rules(cx, &form).await
        },
        CountingAction::SaveMode => {
            let form = ModeForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_counting_mode(cx, &form).await
        },
        CountingAction::SetCount => {
            let form = CountForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            set_counting_count(cx, &form).await
        },
        CountingAction::SaveFailRole => {
            let form = FailRoleForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_counting_fail_role(cx, &form).await
        },
        CountingAction::AddBypass => {
            let form = BypassForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            add_counting_bypass(cx, &form).await
        },
        CountingAction::RemoveBypass => {
            let form = BypassForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            remove_counting_bypass(cx, &form).await
        },
        CountingAction::SaveWebhook => {
            let form = WebhookForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_counting_webhook(cx, &form).await
        },
        CountingAction::SaveCap => {
            let form = CapForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_counting_cap(cx, &form).await
        },
        CountingAction::SaveGoal => {
            let form = GoalForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_counting_goal(cx, &form).await
        },
        CountingAction::SaveUniqueRoles => {
            let form = UniqueRolesForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_counting_unique_roles(cx, &form).await
        },
        CountingAction::SaveTimeoutRole => {
            let form = TimeoutForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_counting_timeout_role(cx, &form).await
        },
        CountingAction::AddAutomation => {
            let form = AddAutomationForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            add_counting_automation(cx, &form).await
        },
        CountingAction::RemoveAutomation => {
            let form = RemoveAutomationForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            remove_counting_automation(cx, &form).await
        },
        CountingAction::AddPositionRole => {
            let form = AddPositionRoleForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            add_counting_position_role(cx, &form).await
        },
        CountingAction::RemovePositionRole => {
            let form = RemovePositionRoleForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            remove_counting_position_role(cx, &form).await
        },
        CountingAction::SaveLiveboard => {
            let form = LiveboardForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            save_counting_liveboard(cx, &form).await
        },
        CountingAction::AddFilter => {
            let form = FilterForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            add_counting_filter(cx, &form).await
        },
        CountingAction::RemoveFilter => {
            let form = RemoveFilterForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            remove_counting_filter(cx, &form).await
        },
        CountingAction::UnlockChannel => {
            let form = UnlockForm::from_pairs(pairs)?;
            form.ensure_path_guild(guild_id)?;
            unlock_counting_channel(cx, &form).await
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
                "Counting channels climb one number at a time. Members can count with sums like 2 x 3 or fractions like 7/2 + 1/2, earn saves, and see stats with /counting."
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
                        let known: Vec<i64> =
                            page.configs.iter().map(|c| c.channel_id).collect();
                        let orphan = state.failed_outside(CHANNEL_FORMS, &known);
                        if orphan && let Some(failure) = state.any_failure() {
                            form_summary(form: "page", message: failure)
                        }
                        channels_section(guild_id: guild_id, page: &page, state: state)
                        #[key(config.channel_id)]
                        for config in &page.configs {
                            channel_panel(
                                guild_id: guild_id,
                                page: &page,
                                config: config,
                                state: state
                            )
                        }
                        saves_section(guild_id: guild_id, page: &page, state: state)
                        board_link(
                            guild_id: guild_id,
                            board: BOARD,
                            bot: Slot::Zayden,
                            label: "See the counting leaderboards"
                        )
                        help_section()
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
