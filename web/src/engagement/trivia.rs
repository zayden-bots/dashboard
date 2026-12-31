use party::TriviaSettings;
use party::trivia::{REVEAL_CHOICES, config};
use topcoat::context::Cx;
use zayden_app::applications::Slot;

use super::counting::flag;
use super::error::EngagementError;
use super::form::form_args;
use super::party::{PartyView, resolve_seat};
use crate::auth::{
    ChannelInfo,
    admin_guild_id,
    app_state,
    db_pool,
    list_guild_channels,
};
use crate::guild::editor;
use crate::guild::seat::{self, SeatView};

form_args! {
    TriviaForm { guild, bot, reveal_secs, review_channel_id, review_correct }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriviaPage {
    pub settings: TriviaSettings,
    pub channels: Result<Vec<ChannelInfo>, String>,
}

fn parse_optional_id(
    raw: &str,
    label: &'static str,
) -> Result<Option<i64>, EngagementError> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    raw.trim()
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .map(Some)
        .ok_or(EngagementError::Invalid(label))
}

fn parse_reveal_secs(raw: &str) -> Result<i32, EngagementError> {
    raw.trim()
        .parse::<i32>()
        .ok()
        .filter(|secs| REVEAL_CHOICES.iter().any(|(_, choice)| choice == secs))
        .ok_or(EngagementError::InvalidRevealSecs)
}

pub async fn load_trivia_page(
    cx: &Cx,
    guild: &str,
    view: &PartyView,
) -> Result<TriviaPage, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;
    let app = app_state(cx)?;
    let pool = db_pool(cx)?;

    let seats: Vec<SeatView> = seat::seats(app, guild_id)
        .await?
        .into_iter()
        .filter(|seat| seat.present)
        .collect();
    let current = seats
        .iter()
        .find(|seat| seat.slot == view.bot)
        .or_else(|| seats.first())
        .ok_or_else(|| EngagementError::BotAbsent(Slot::Zayden.name()))?;
    let slot = current.slot;

    let settings = party::settings::get(pool, guild_id, slot)
        .await
        .map_err(|e| super::party::party_error(e, None))?
        .trivia;
    let channels = list_guild_channels(cx, guild).await.map_err(|e| e.to_string());

    Ok(TriviaPage { settings, channels })
}

pub async fn save_trivia(cx: &Cx, form: &TriviaForm) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let pool = db_pool(cx)?;

    let settings = TriviaSettings {
        reveal_secs: parse_reveal_secs(&form.reveal_secs)?,
        review_channel_id: parse_optional_id(&form.review_channel_id, "channel")?,
        review_correct: flag(&form.review_correct)?,
    };

    let by = editor(cx).await?;
    config::save(pool, seat.guild_id, seat.slot, &settings, by)
        .await
        .map_err(|e| super::party::party_error(e, None))
}
