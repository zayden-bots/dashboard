use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, component, view};

use super::{
    CHESS,
    CHESS_FORM,
    CHESS_OFF_FORM,
    DiscoverAction,
    FREEGAMES,
    FREEGAMES_FORM,
    FREEGAMES_OFF_FORM,
    PAGE,
};
use crate::app::guild::guild_id::engagement::action::form_action;
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::field_row::{Range, form_summary, select_row, text_row};
use crate::components::pickers::{Channel, channel_options};
use crate::components::save_bar::save_bar;
use crate::engagement::discover::DiscoverPage;
use crate::engagement::games::CHANNELS_UNAVAILABLE;
use crate::engagement::{TEXT_KINDS, channel_label};

#[component]
pub(super) async fn chess_section(
    cx: &Cx,
    guild_id: &str,
    page: &DiscoverPage,
    state: &PageState,
) -> Result<impl View> {
    let sent = state.sent(CHESS_FORM);
    let sent_off = state.sent(CHESS_OFF_FORM);
    let settings = &page.settings;
    let channels = page.channels.as_deref().unwrap_or_default();
    let status = settings.chess_channel_id.map_or_else(
        || "Off".to_owned(),
        |id| {
            format!(
                "Posts the Lichess daily puzzle at {:02}:00 UTC in {}",
                settings.chess_hour_utc,
                channel_label(channels, &id.to_string())
            )
        },
    );
    let stored_channel =
        settings.chess_channel_id.map_or_default(|id| id.to_string());
    let stored_hour = settings.chess_hour_utc.to_string();
    let all: Vec<Channel> = page
        .channels
        .as_ref()
        .map_or_default(|channels| channels.iter().map(Channel::from).collect());
    let built = channel_options(
        page.channels.as_ref().map(|_| all.as_slice()).map_err(String::as_str),
        TEXT_KINDS,
    );
    let options = built.ok().ok_or(CHANNELS_UNAVAILABLE);
    let is_on = settings.chess_channel_id.is_some();

    Ok(view! {
        <section
            class="settings-section"
            id=(CHESS)
            aria-labelledby="discover-chess-title"
        >
            <h2 class="label" id="discover-chess-title">"Daily chess puzzle"</h2>
            <p class="page-lead">(status.as_str())</p>
            <form
                method="post"
                action=(form_action(guild_id, PAGE, DiscoverAction::Chess))
                data-pending=""
                data-dirty-guard=""
            >
                if let Some(message) = sent.summary() {
                    form_summary(form: CHESS_FORM, message: message)
                }
                <input type="hidden" name="guild" value=(guild_id)>
                select_row(
                    form: CHESS_FORM,
                    name: "channel_id",
                    label: "Channel",
                    selected: sent.value("channel_id", &stored_channel),
                    options: options,
                    required: true,
                    error: sent.error("channel_id")
                )
                text_row(
                    form: CHESS_FORM,
                    name: "hour",
                    label: "Hour (UTC)",
                    value: sent.value("hour", &stored_hour),
                    range: Some(Range { min: 0, max: Some(23) }),
                    required: true,
                    error: sent.error("hour")
                )
                save_bar(notice: state.notice_for(CHESS))
            </form>
            if is_on {
                <form
                    method="post"
                    action=(form_action(guild_id, PAGE, DiscoverAction::ChessOff))
                    data-pending=""
                >
                    if let Some(message) = sent_off.summary() {
                        form_summary(form: CHESS_OFF_FORM, message: message)
                    }
                    <input type="hidden" name="guild" value=(guild_id)>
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

#[component]
pub(super) async fn freegames_section(
    cx: &Cx,
    guild_id: &str,
    page: &DiscoverPage,
    state: &PageState,
) -> Result<impl View> {
    let sent = state.sent(FREEGAMES_FORM);
    let sent_off = state.sent(FREEGAMES_OFF_FORM);
    let settings = &page.settings;
    let channels = page.channels.as_deref().unwrap_or_default();
    let status = settings.freegames_channel_id.map_or_else(
        || "Off".to_owned(),
        |id| {
            format!(
                "Posts new free-game giveaways in {}, checked hourly",
                channel_label(channels, &id.to_string())
            )
        },
    );
    let stored_channel =
        settings.freegames_channel_id.map_or_default(|id| id.to_string());
    let all: Vec<Channel> = page
        .channels
        .as_ref()
        .map_or_default(|channels| channels.iter().map(Channel::from).collect());
    let built = channel_options(
        page.channels.as_ref().map(|_| all.as_slice()).map_err(String::as_str),
        TEXT_KINDS,
    );
    let options = built.ok().ok_or(CHANNELS_UNAVAILABLE);
    let is_on = settings.freegames_channel_id.is_some();

    Ok(view! {
        <section
            class="settings-section"
            id=(FREEGAMES)
            aria-labelledby="discover-freegames-title"
        >
            <h2 class="label" id="discover-freegames-title">"Free games"</h2>
            <p class="page-lead">(status.as_str())</p>
            <form
                method="post"
                action=(form_action(guild_id, PAGE, DiscoverAction::FreeGames))
                data-pending=""
                data-dirty-guard=""
            >
                if let Some(message) = sent.summary() {
                    form_summary(form: FREEGAMES_FORM, message: message)
                }
                <input type="hidden" name="guild" value=(guild_id)>
                select_row(
                    form: FREEGAMES_FORM,
                    name: "channel_id",
                    label: "Channel",
                    selected: sent.value("channel_id", &stored_channel),
                    options: options,
                    required: true,
                    error: sent.error("channel_id")
                )
                save_bar(notice: state.notice_for(FREEGAMES))
            </form>
            if is_on {
                <form
                    method="post"
                    action=(form_action(guild_id, PAGE, DiscoverAction::FreeGamesOff))
                    data-pending=""
                >
                    if let Some(message) = sent_off.summary() {
                        form_summary(form: FREEGAMES_OFF_FORM, message: message)
                    }
                    <input type="hidden" name="guild" value=(guild_id)>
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
