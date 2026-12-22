use party::trivia::REVEAL_CHOICES;
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, attributes, component, view};
use twilight_model::channel::ChannelType;

use super::{PAGE, PartyAction, TIER_FORM, TIER_ROW_FORM, TRIVIA, TRIVIA_FORM};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::data_table::{data_cell, data_row, data_table};
use crate::components::empty_state::empty_state;
use crate::components::field_row::{
    Range,
    field_id,
    field_row,
    form_summary,
    select_row,
    text_row,
    toggle_row,
};
use crate::components::pickers::{Channel, Role, channel_options, role_options};
use crate::components::save_bar::save_bar;
use crate::components::select::select;
use crate::engagement::party::PartySeat;
use crate::engagement::trivia::TriviaPage;

const REVIEW_CHANNEL_KINDS: &[ChannelType] =
    &[ChannelType::GuildText, ChannelType::GuildAnnouncement];
const CHANNELS_UNAVAILABLE: &str = "Couldn't reach Discord, so the channel list is unavailable. Saving keeps the current value.";
const ROLES_UNAVAILABLE: &str = "Couldn't reach Discord, so the role list is unavailable. Saving keeps the current value.";
const TIER_COLUMNS: &[&str] = &["Points", "Role", "Actions"];

fn role_name(
    roles: &std::result::Result<Vec<crate::auth::RoleInfo>, String>,
    id: i64,
) -> String {
    let wanted = id.to_string();
    let name = roles
        .as_ref()
        .ok()
        .and_then(|roles| roles.iter().find(|role| role.id == wanted))
        .map_or(wanted.as_str(), |role| role.name.as_str());

    format!("@{name}")
}

#[component]
pub(super) async fn trivia_settings_section(
    cx: &Cx,
    guild_id: &str,
    current: &PartySeat,
    trivia: &TriviaPage,
    state: &PageState,
) -> Result<impl View> {
    let sent = state.sent(TRIVIA_FORM);
    let settings = &trivia.settings;
    let reveal_id = field_id(TRIVIA_FORM, "reveal_secs");
    let stored_reveal = settings.reveal_secs.to_string();
    let selected_reveal = sent.value("reveal_secs", &stored_reveal);
    let reveal_options: Vec<(&str, String, bool)> = REVEAL_CHOICES
        .iter()
        .map(|(text, secs)| {
            let value = secs.to_string();
            let picked = value == selected_reveal;
            (*text, value, picked)
        })
        .collect();
    let stored_channel =
        settings.review_channel_id.map_or_default(|id| id.to_string());
    let stored_review_correct =
        if settings.review_correct { "true" } else { "false" };
    let review_correct =
        sent.value("review_correct", stored_review_correct) == "true";
    let stored_weekly = settings.weekly_role_id.map_or_default(|id| id.to_string());
    let stored_monthly =
        settings.monthly_role_id.map_or_default(|id| id.to_string());

    let channels: Vec<Channel> = trivia
        .channels
        .as_ref()
        .map_or_default(|channels| channels.iter().map(Channel::from).collect());
    let channel_choices = channel_options(
        trivia
            .channels
            .as_ref()
            .map(|_| channels.as_slice())
            .map_err(String::as_str),
        REVIEW_CHANNEL_KINDS,
    )
    .ok()
    .ok_or(CHANNELS_UNAVAILABLE);
    let roles: Vec<Role> = trivia
        .roles
        .as_ref()
        .map_or_default(|roles| roles.iter().map(Role::from).collect());
    let weekly_choices = role_options(
        trivia.roles.as_ref().map(|_| roles.as_slice()).map_err(String::as_str),
    )
    .ok()
    .ok_or(ROLES_UNAVAILABLE);
    let monthly_choices = weekly_choices.clone();

    Ok(view! {
        <section
            class="settings-section"
            id=(TRIVIA)
            aria-labelledby="party-trivia-title"
        >
            <h2 class="label" id="party-trivia-title">"Trivia"</h2>
            <form
                method="post"
                action=(form_action(guild_id, PAGE, PartyAction::Trivia))
                data-pending=""
                data-dirty-guard=""
            >
                if let Some(message) = sent.summary() {
                    form_summary(form: TRIVIA_FORM, message: message)
                }
                <input type="hidden" name="guild" value=(guild_id)>
                <input type="hidden" name="bot" value=(current.slot.as_str())>
                field_row(
                    id: &reveal_id,
                    label: "Default reveal time",
                    error: sent.error("reveal_secs"),
                    select(
                        attrs: attributes! {
                            id=(reveal_id.as_str())
                            name="reveal_secs"
                            required=(true)
                        },
                        #[key(value.as_str())]
                        for (text, value, picked) in &reveal_options {
                            <option value=(value.as_str()) selected=(*picked)>
                                (*text)
                            </option>
                        }
                    )
                )
                select_row(
                    form: TRIVIA_FORM,
                    name: "review_channel_id",
                    label: "Staff review channel",
                    selected: sent.value("review_channel_id", &stored_channel),
                    options: channel_choices,
                    help: Some(
                        "Free servers: open answers that can't be auto-marked are sent here for Correct/Incorrect.",
                    ),
                    error: sent.error("review_channel_id"),
                    empty: "Off"
                )
                toggle_row(
                    form: TRIVIA_FORM,
                    name: "review_correct",
                    label: "Post auto-correct answers",
                    value: review_correct,
                    help: Some(
                        "Also sends every answer that is marked correct automatically to the staff review channel as it comes in, so it can be logged before the round ends.",
                    ),
                    error: sent.error("review_correct")
                )
                select_row(
                    form: TRIVIA_FORM,
                    name: "weekly_role_id",
                    label: "Weekly champion role",
                    selected: sent.value("weekly_role_id", &stored_weekly),
                    options: weekly_choices,
                    error: sent.error("weekly_role_id"),
                    empty: "Off"
                )
                select_row(
                    form: TRIVIA_FORM,
                    name: "monthly_role_id",
                    label: "Monthly champion role",
                    selected: sent.value("monthly_role_id", &stored_monthly),
                    options: monthly_choices,
                    error: sent.error("monthly_role_id"),
                    empty: "Off"
                )
                save_bar(notice: state.notice_for(TRIVIA))
            </form>
        </section>
    }
    .boxed())
}

#[component]
pub(super) async fn tiers_section(
    cx: &Cx,
    guild_id: &str,
    current: &PartySeat,
    trivia: &TriviaPage,
    state: &PageState,
) -> Result<impl View> {
    let sent = state.sent(TIER_FORM);
    let removed = state.sent(TIER_ROW_FORM);
    let roles: Vec<Role> = trivia
        .roles
        .as_ref()
        .map_or_default(|roles| roles.iter().map(Role::from).collect());
    let role_choices = role_options(
        trivia.roles.as_ref().map(|_| roles.as_slice()).map_err(String::as_str),
    )
    .ok()
    .ok_or(ROLES_UNAVAILABLE);

    Ok(view! {
        <section
            class="settings-section"
            id="party-tiers"
            aria-labelledby="party-tiers-title"
        >
            <h2 class="label" id="party-tiers-title">"Trivia role tiers"</h2>
            if let Some(message) = removed.summary() {
                form_summary(form: TIER_ROW_FORM, message: message)
            }
            if trivia.tiers.is_empty() {
                empty_state(
                    title: "No tiers yet",
                    text: "Add a tier to give members a role once they reach a number of correct answers."
                )
            } else {
                data_table(
                    caption: "Trivia role tiers",
                    columns: TIER_COLUMNS,
                    #[key(tier.points)]
                    for tier in &trivia.tiers {
                        data_row(
                            data_cell(
                                label: "Points",
                                header: true,
                                numeric: true,
                                (tier.points)
                            )
                            data_cell(
                                label: "Role",
                                (role_name(&trivia.roles, tier.role_id))
                            )
                            data_cell(
                                label: "Actions",
                                <form
                                    method="post"
                                    action=(form_action(
                                        guild_id,
                                        PAGE,
                                        PartyAction::RemoveTier,
                                    ))
                                    data-pending=""
                                >
                                    <input type="hidden" name="guild" value=(guild_id)>
                                    <input
                                        type="hidden"
                                        name="bot"
                                        value=(current.slot.as_str())
                                    >
                                    <input
                                        type="hidden"
                                        name="points"
                                        value=(tier.points.to_string())
                                    >
                                    <button
                                        type="submit"
                                        class=(button_variants(
                                            ButtonVariant::Secondary,
                                            ButtonSize::Md,
                                        ))
                                    >
                                        "Remove"
                                    </button>
                                </form>
                            )
                        )
                    }
                )
            }
            <p class="field-hint">"Members keep only their highest tier role."</p>
            <form
                method="post"
                action=(form_action(guild_id, PAGE, PartyAction::AddTier))
                data-pending=""
                data-dirty-guard=""
            >
                if let Some(message) = sent.summary() {
                    form_summary(form: TIER_FORM, message: message, outcome: "Not saved")
                }
                <input type="hidden" name="guild" value=(guild_id)>
                <input type="hidden" name="bot" value=(current.slot.as_str())>
                text_row(
                    form: TIER_FORM,
                    name: "points",
                    label: "Points",
                    value: sent.value("points", ""),
                    range: Some(Range { min: 1, max: None }),
                    required: true,
                    error: sent.error("points")
                )
                select_row(
                    form: TIER_FORM,
                    name: "role_id",
                    label: "Role",
                    selected: sent.value("role_id", ""),
                    options: role_choices,
                    required: true,
                    error: sent.error("role_id")
                )
                <div class="form-actions">
                    <button
                        type="submit"
                        class=(button_variants(ButtonVariant::Primary, ButtonSize::Md))
                    >
                        "Save tier"
                    </button>
                </div>
            </form>
        </section>
    }
    .boxed())
}
