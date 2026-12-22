use party::trivia::REVEAL_CHOICES;
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, attributes, component, view};
use twilight_model::channel::ChannelType;

use super::{PAGE, PartyAction, TRIVIA, TRIVIA_FORM};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::field_row::{
    field_id,
    field_row,
    form_summary,
    select_row,
    toggle_row,
};
use crate::components::pickers::{Channel, channel_options};
use crate::components::save_bar::save_bar;
use crate::components::select::select;
use crate::engagement::party::PartySeat;
use crate::engagement::trivia::TriviaPage;

const REVIEW_CHANNEL_KINDS: &[ChannelType] =
    &[ChannelType::GuildText, ChannelType::GuildAnnouncement];
const CHANNELS_UNAVAILABLE: &str = "Couldn't reach Discord, so the channel list is unavailable. Saving keeps the current value.";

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
                save_bar(notice: state.notice_for(TRIVIA))
            </form>
        </section>
    }
    .boxed())
}
