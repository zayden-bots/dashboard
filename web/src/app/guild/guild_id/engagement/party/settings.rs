use party::PromptKind;
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, attributes, component, view};
use twilight_model::channel::ChannelType;

use super::{
    KINDS,
    KINDS_FORM,
    PAGE,
    PartyAction,
    QOTD,
    QOTD_FORM,
    QOTD_OFF_FORM,
    kind_label,
};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::auth::ChannelInfo;
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::checkbox::checkbox;
use crate::components::field_row::{Range, form_summary, select_row, text_row};
use crate::components::pickers::{Channel, channel_options};
use crate::components::save_bar::save_bar;
use crate::engagement::party::{PartyPage, PartySeat};

const CHANNELS_UNAVAILABLE: &str = "Couldn't reach Discord, so the channel list is unavailable and question-of-the-day settings can't be saved right now.";
const QOTD_CHANNEL_KINDS: &[ChannelType] =
    &[ChannelType::GuildText, ChannelType::GuildAnnouncement];

fn channel_name(
    channels: &std::result::Result<Vec<ChannelInfo>, String>,
    id: i64,
) -> String {
    let wanted = id.to_string();
    let name = channels
        .as_ref()
        .ok()
        .and_then(|channels| channels.iter().find(|channel| channel.id == wanted))
        .map_or(wanted.as_str(), |channel| channel.name.as_str());

    format!("#{name}")
}

#[component]
pub(super) async fn kinds_section(
    cx: &Cx,
    guild_id: &str,
    current: &PartySeat,
    page: &PartyPage,
    state: &PageState,
) -> Result<impl View> {
    let sent = state.sent(KINDS_FORM);
    let kinds = PromptKind::ALL;

    Ok(view! {
        <section
            class="settings-section"
            id=(KINDS)
            aria-labelledby="party-kinds-title"
        >
            <h2 class="label" id="party-kinds-title">"Game types"</h2>
            <p class="page-lead">
                "Untick a game type to switch it off in this server."
            </p>
            <form
                method="post"
                action=(form_action(guild_id, PAGE, PartyAction::Kinds))
                data-pending=""
                data-dirty-guard=""
            >
                if let Some(message) = sent.summary() {
                    form_summary(form: KINDS_FORM, message: message)
                }
                <input type="hidden" name="guild" value=(guild_id)>
                <input type="hidden" name="bot" value=(current.slot.as_str())>
                <div class="flex flex-col gap-2">
                    #[key(kind.as_str())]
                    for kind in &kinds {
                        let id = format!("party-kind-{}", kind.as_str());
                        <div class="flex items-center gap-2">
                            checkbox(
                                attrs: attributes! {
                                    id=(id.as_str())
                                    name="enabled"
                                    value=(kind.as_str())
                                    checked=(page.settings.is_enabled(*kind))
                                }
                            )
                            <label for=(id.as_str())>(kind_label(*kind))</label>
                        </div>
                    }
                </div>
                save_bar(notice: state.notice_for(KINDS))
            </form>
        </section>
    }
    .boxed())
}

#[component]
pub(super) async fn qotd_section(
    cx: &Cx,
    guild_id: &str,
    current: &PartySeat,
    page: &PartyPage,
    state: &PageState,
) -> Result<impl View> {
    let sent = state.sent(QOTD_FORM);
    let sent_off = state.sent(QOTD_OFF_FORM);
    let settings = &page.settings;
    let status = match (settings.qotd_channel_id, settings.qotd_hour_utc) {
        (Some(channel), Some(hour)) => format!(
            "Posts daily at {hour:02}:00 UTC in {}",
            channel_name(&page.channels, channel)
        ),
        _ => "Off".to_owned(),
    };
    let stored_channel =
        settings.qotd_channel_id.map_or_default(|id| id.to_string());
    let stored_hour = settings.qotd_hour_utc.map_or_default(|hour| hour.to_string());
    let channels: Vec<Channel> = page
        .channels
        .as_ref()
        .map_or_default(|channels| channels.iter().map(Channel::from).collect());
    let built = channel_options(
        page.channels.as_ref().map(|_| channels.as_slice()).map_err(String::as_str),
        QOTD_CHANNEL_KINDS,
    );
    let options = built.ok().ok_or(CHANNELS_UNAVAILABLE);
    let is_on = settings.qotd_channel_id.is_some();

    Ok(view! {
        <section class="settings-section" id=(QOTD) aria-labelledby="party-qotd-title">
            <h2 class="label" id="party-qotd-title">"Question of the day"</h2>
            <p class="page-lead">(status.as_str())</p>
            <form
                method="post"
                action=(form_action(guild_id, PAGE, PartyAction::Qotd))
                data-pending=""
                data-dirty-guard=""
            >
                if let Some(message) = sent.summary() {
                    form_summary(form: QOTD_FORM, message: message)
                }
                <input type="hidden" name="guild" value=(guild_id)>
                <input type="hidden" name="bot" value=(current.slot.as_str())>
                select_row(
                    form: QOTD_FORM,
                    name: "channel_id",
                    label: "Channel",
                    selected: sent.value("channel_id", &stored_channel),
                    options: options,
                    required: true,
                    error: sent.error("channel_id")
                )
                text_row(
                    form: QOTD_FORM,
                    name: "hour",
                    label: "Hour (UTC)",
                    value: sent.value("hour", &stored_hour),
                    range: Some(Range { min: 0, max: Some(23) }),
                    required: true,
                    error: sent.error("hour")
                )
                save_bar(notice: state.notice_for(QOTD))
            </form>
            if is_on {
                <form
                    method="post"
                    action=(form_action(guild_id, PAGE, PartyAction::QotdOff))
                    data-pending=""
                >
                    if let Some(message) = sent_off.summary() {
                        form_summary(form: QOTD_OFF_FORM, message: message)
                    }
                    <input type="hidden" name="guild" value=(guild_id)>
                    <input type="hidden" name="bot" value=(current.slot.as_str())>
                    <div class="form-actions">
                        <button
                            type="submit"
                            class=(button_variants(
                                ButtonVariant::Secondary,
                                ButtonSize::Md,
                            ))
                        >
                            "Turn off"
                        </button>
                    </div>
                </form>
            }
        </section>
    }
    .boxed())
}
