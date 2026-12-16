use std::fmt::Write as _;
use std::str::FromStr;

use party::deck::{self, DeckEntry, Source};
use party::settings::{self, PartySettings};
use party::trivia::Period;
use party::{NewPrompt, PartyError, PromptKind, Rating, Trivia};
use topcoat::context::Cx;
use topcoat::router::request::uri;
use twilight_model::channel::ChannelType;
use url::form_urlencoded;
use zayden_app::applications::Slot;

use super::error::{EngagementError, server_err};
use super::form::form_args;
use crate::auth::{
    ChannelInfo,
    admin_guild_id,
    app_state,
    current_user_id,
    db_pool,
    list_guild_channels,
};
use crate::guild::seat::{self, SeatView};

pub const DECK_PAGE_SIZE: usize = 50;

#[must_use]
pub const fn slot_rating(slot: Slot) -> Rating {
    match slot {
        Slot::Zayden => Rating::Teen,
        Slot::Maria => Rating::Adult,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartySeat {
    pub guild_id: i64,
    pub slot: Slot,
    pub application_id: i64,
    pub rating: Rating,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckPage {
    pub kind: PromptKind,
    pub guild_rows: Vec<DeckEntry>,
    pub global_rows: Vec<DeckEntry>,
    pub page: usize,
    pub has_next: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartyPage {
    pub seats: Vec<SeatView>,
    pub current: Option<PartySeat>,
    pub settings: PartySettings,
    pub channels: Result<Vec<ChannelInfo>, String>,
    pub deck: Option<DeckPage>,
}

form_args! {
    SeatForm { guild, bot }
}

form_args! {
    QotdForm { guild, bot, channel_id, hour }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindsForm {
    pub guild: String,
    pub bot: String,
    pub enabled: Vec<PromptKind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptRefForm {
    pub guild: String,
    pub bot: String,
    pub kind: PromptKind,
    pub id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptForm {
    pub guild: String,
    pub bot: String,
    pub kind: PromptKind,
    pub id: Option<i64>,
    pub body: String,
    pub trivia: Option<Trivia>,
}

pub(super) fn party_error(
    error: PartyError,
    kind: Option<PromptKind>,
) -> EngagementError {
    match error {
        PartyError::InvalidBody if kind == Some(PromptKind::Wyr) => {
            EngagementError::PromptWyr
        },
        PartyError::InvalidBody => EngagementError::PromptBody,
        PartyError::InvalidTrivia
        | PartyError::UnexpectedTrivia
        | PartyError::OpenWithChoices
        | PartyError::InvalidQuestion => EngagementError::PromptTrivia,
        PartyError::InvalidRole => EngagementError::TriviaUnsafeRole,
        PartyError::RoleOverlap => EngagementError::TriviaRoleOverlap,
        PartyError::InvalidAnswer => EngagementError::Invalid("answer"),
        PartyError::InvalidRevealSecs => EngagementError::InvalidRevealSecs,
        PartyError::TooManyTiers => EngagementError::TooManyTiers,
        PartyError::TierRoleTaken => EngagementError::TierRoleTaken,
        PartyError::NotFound => EngagementError::PromptNotFound,
        PartyError::DeckFull => EngagementError::DeckFull,
        PartyError::InvalidQotdHour => EngagementError::QotdHour,
        PartyError::UnknownValue { field: "channel", .. } => {
            EngagementError::QotdChannel
        },
        PartyError::UnknownValue { field: "kind", .. } => {
            EngagementError::Invalid("kind")
        },
        PartyError::UnknownValue { field: "role", .. } => {
            EngagementError::Invalid("role")
        },
        PartyError::UnknownValue { field: "points", .. } => {
            EngagementError::Invalid("points")
        },
        other @ (PartyError::Database(_)
        | PartyError::Changed
        | PartyError::CustomNeedsReview
        | PartyError::UnknownValue { .. }
        | PartyError::Seed { .. }
        | PartyError::Discord(_)
        | PartyError::Json(_)
        | PartyError::Round(_)
        | PartyError::KindDisabled(_)
        | PartyError::EmptyDeck(_)
        | PartyError::GuildOnly
        | PartyError::InvalidChoices
        | PartyError::NoSpinTarget
        | PartyError::NoChannelAccess
        | PartyError::InvalidTarget
        | PartyError::InvalidCustomId(_)
        | PartyError::MissingOption(_)
        | PartyError::NotManager
        | PartyError::NotTriviaStaff
        | PartyError::QotdNotSetUp
        | PartyError::QotdPostFailed
        | PartyError::UnknownAction
        | PartyError::StyleUnavailable
        | PartyError::NoGif
        | PartyError::NotOurMessage
        | PartyError::ReportCooldown
        | PartyError::NotStaff
        | PartyError::NeedsManageRoles
        | PartyError::RoleTooHigh
        | PartyError::Ai(_)) => server_err(other),
    }
}

fn take(
    slot: &mut Option<String>,
    key: &str,
    value: String,
) -> Result<(), EngagementError> {
    if slot.is_some() {
        return Err(EngagementError::DuplicateField(key.to_owned()));
    }
    *slot = Some(value);
    Ok(())
}

fn required(
    value: Option<String>,
    name: &'static str,
) -> Result<String, EngagementError> {
    value.ok_or(EngagementError::MissingField(name))
}

fn parse_kind(raw: &str) -> Result<PromptKind, EngagementError> {
    PromptKind::from_str(raw).map_err(|_e| EngagementError::Invalid("kind"))
}

fn parse_id(raw: &str) -> Result<i64, EngagementError> {
    raw.trim()
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or(EngagementError::Invalid("prompt id"))
}

fn ensure_guild(form_guild: &str, path_guild: &str) -> Result<(), EngagementError> {
    if form_guild == path_guild {
        Ok(())
    } else {
        Err(EngagementError::GuildMismatch)
    }
}

impl KindsForm {
    pub fn from_pairs(
        pairs: Vec<(String, String)>,
    ) -> Result<Self, EngagementError> {
        let (mut guild, mut bot, mut enabled) = (None, None, Vec::new());

        for (key, value) in pairs {
            match key.as_str() {
                "guild" => take(&mut guild, &key, value)?,
                "bot" => take(&mut bot, &key, value)?,
                "enabled" => {
                    let kind = parse_kind(&value)?;
                    if enabled.contains(&kind) {
                        return Err(EngagementError::DuplicateField(key));
                    }
                    enabled.push(kind);
                },
                _ => return Err(EngagementError::UnknownField(key)),
            }
        }

        Ok(Self {
            guild: required(guild, "guild")?,
            bot: required(bot, "bot")?,
            enabled,
        })
    }

    pub fn ensure_path_guild(
        &self,
        path_guild: &str,
    ) -> Result<(), EngagementError> {
        ensure_guild(&self.guild, path_guild)
    }
}

impl PromptRefForm {
    pub fn from_pairs(
        pairs: Vec<(String, String)>,
    ) -> Result<Self, EngagementError> {
        let (mut guild, mut bot, mut kind, mut id) = (None, None, None, None);

        for (key, value) in pairs {
            match key.as_str() {
                "guild" => take(&mut guild, &key, value)?,
                "bot" => take(&mut bot, &key, value)?,
                "kind" => take(&mut kind, &key, value)?,
                "id" => take(&mut id, &key, value)?,
                _ => return Err(EngagementError::UnknownField(key)),
            }
        }

        Ok(Self {
            guild: required(guild, "guild")?,
            bot: required(bot, "bot")?,
            kind: parse_kind(&required(kind, "kind")?)?,
            id: parse_id(&required(id, "id")?)?,
        })
    }

    pub fn ensure_path_guild(
        &self,
        path_guild: &str,
    ) -> Result<(), EngagementError> {
        ensure_guild(&self.guild, path_guild)
    }
}

impl PromptForm {
    pub fn from_pairs(
        pairs: Vec<(String, String)>,
    ) -> Result<Self, EngagementError> {
        let (mut guild, mut bot, mut kind, mut body) = (None, None, None, None);
        let (mut id, mut answer) = (None, None);
        let (mut format, mut accepted) = (None, None);
        let (mut first, mut second, mut third, mut fourth) =
            (None, None, None, None);

        for (key, value) in pairs {
            match key.as_str() {
                "guild" => take(&mut guild, &key, value)?,
                "bot" => take(&mut bot, &key, value)?,
                "kind" => take(&mut kind, &key, value)?,
                "body" => take(&mut body, &key, value)?,
                "id" => take(&mut id, &key, value)?,
                "answer" => take(&mut answer, &key, value)?,
                "format" => take(&mut format, &key, value)?,
                "accepted" => take(&mut accepted, &key, value)?,
                "choice_1" => take(&mut first, &key, value)?,
                "choice_2" => take(&mut second, &key, value)?,
                "choice_3" => take(&mut third, &key, value)?,
                "choice_4" => take(&mut fourth, &key, value)?,
                _ => return Err(EngagementError::UnknownField(key)),
            }
        }

        let kind = parse_kind(&required(kind, "kind")?)?;
        let id = match id.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(raw) => Some(parse_id(raw)?),
        };
        let trivia = trivia_format(
            kind,
            format.as_deref().unwrap_or_default(),
            [
                first.as_deref().unwrap_or_default(),
                second.as_deref().unwrap_or_default(),
                third.as_deref().unwrap_or_default(),
                fourth.as_deref().unwrap_or_default(),
            ],
            answer.as_deref().unwrap_or_default(),
            accepted.as_deref().unwrap_or_default(),
        )?;

        Ok(Self {
            guild: required(guild, "guild")?,
            bot: required(bot, "bot")?,
            kind,
            id,
            body: required(body, "body")?,
            trivia,
        })
    }

    pub fn ensure_path_guild(
        &self,
        path_guild: &str,
    ) -> Result<(), EngagementError> {
        ensure_guild(&self.guild, path_guild)
    }
}

pub fn trivia_fields(
    kind: PromptKind,
    choices: [&str; 4],
    answer: &str,
) -> Result<Option<Trivia>, EngagementError> {
    if kind != PromptKind::Trivia {
        let stray = choices.iter().any(|choice| !choice.trim().is_empty())
            || !answer.trim().is_empty();
        return if stray { Err(EngagementError::PromptTrivia) } else { Ok(None) };
    }

    let named = answer
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|number| (1..=4).contains(number))
        .ok_or(EngagementError::PromptTrivia)?;

    let mut kept = Vec::new();
    let mut answer_index = None;
    for (index, choice) in choices.iter().enumerate() {
        let choice = choice.trim();
        if choice.is_empty() {
            continue;
        }
        if usize::from(named) == index + 1 {
            answer_index = Some(kept.len());
        }
        kept.push(choice.to_owned());
    }

    let answer = answer_index.ok_or(EngagementError::PromptTrivia)?;
    Ok(Some(Trivia::Choice { choices: kept, answer }))
}

fn trivia_format(
    kind: PromptKind,
    format: &str,
    choices: [&str; 4],
    answer: &str,
    accepted: &str,
) -> Result<Option<Trivia>, EngagementError> {
    let format = match format.trim() {
        "" => "choice",
        other => other,
    };
    let has_accepted = !accepted.trim().is_empty();

    match (kind == PromptKind::Trivia, format) {
        (true, "open") => {
            let stray = choices.iter().any(|choice| !choice.trim().is_empty())
                || !answer.trim().is_empty();
            if stray {
                return Err(EngagementError::PromptTrivia);
            }
            let accepted = accepted
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect();
            Ok(Some(Trivia::Open { accepted }))
        },
        (_, "choice") if !has_accepted => trivia_fields(kind, choices, answer),
        _ => Err(EngagementError::PromptTrivia),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartyView {
    pub bot: Slot,
    pub kind: PromptKind,
    pub page: usize,
    pub edit: Option<i64>,
    pub trivia_period: Period,
    pub trivia_page: u32,
}

impl PartyView {
    #[must_use]
    pub fn parse(query: Option<&str>) -> Self {
        let (mut bot, mut kind, mut page, mut edit) = (None, None, None, None);
        let (mut trivia_period, mut trivia_page) = (None, None);

        for (key, value) in
            form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        {
            match key.as_ref() {
                "bot" if bot.is_none() => bot = Some(value),
                "kind" if kind.is_none() => kind = Some(value),
                "page" if page.is_none() => page = Some(value),
                "edit" if edit.is_none() => edit = Some(value),
                "tp" if trivia_period.is_none() => trivia_period = Some(value),
                "tpage" if trivia_page.is_none() => trivia_page = Some(value),
                _ => {},
            }
        }

        Self {
            bot: bot
                .and_then(|raw| Slot::from_str(&raw).ok())
                .unwrap_or(Slot::Zayden),
            kind: kind
                .and_then(|raw| PromptKind::from_str(&raw).ok())
                .unwrap_or(PromptKind::Truth),
            page: page
                .and_then(|raw| raw.trim().parse::<usize>().ok())
                .filter(|page| *page >= 1)
                .unwrap_or(1),
            edit: edit
                .and_then(|raw| raw.trim().parse::<i64>().ok())
                .filter(|id| *id > 0),
            trivia_period: trivia_period
                .and_then(|raw| Period::from_str(&raw).ok())
                .unwrap_or(Period::All),
            trivia_page: trivia_page
                .and_then(|raw| raw.trim().parse::<u32>().ok())
                .unwrap_or(0),
        }
    }

    #[must_use]
    pub fn from_request(cx: &Cx) -> Self {
        Self::parse(uri(cx).query())
    }

    #[must_use]
    pub fn href(&self, guild_segment: &str) -> String {
        let mut href = format!(
            "/guild/{guild_segment}/party?bot={}&kind={}",
            self.bot.as_str(),
            self.kind.as_str()
        );
        if self.page > 1 {
            let _ = write!(href, "&page={}", self.page);
        }
        if self.trivia_period != Period::All {
            let _ = write!(href, "&tp={}", self.trivia_period.as_str());
        }
        if self.trivia_page > 0 {
            let _ = write!(href, "&tpage={}", self.trivia_page);
        }
        if let Some(id) = self.edit {
            let _ = write!(href, "&edit={id}#prompt-editor");
        }
        href
    }
}

pub async fn resolve_seat(
    cx: &Cx,
    guild: &str,
    bot: &str,
) -> Result<PartySeat, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;
    let app = app_state(cx)?;
    let slot = seat::parse_bot(app, Some(bot))?;
    let view = seat::seat(app, guild_id, slot).await?;

    if !view.present {
        return Err(EngagementError::BotAbsent(slot.name()));
    }

    Ok(PartySeat {
        guild_id,
        slot,
        application_id: view.application_id,
        rating: slot_rating(slot),
        name: view.name,
    })
}

pub async fn load_party_page(
    cx: &Cx,
    guild: &str,
    view: &PartyView,
) -> Result<PartyPage, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;
    let app = app_state(cx)?;
    let pool = db_pool(cx)?;

    let seats: Vec<SeatView> = seat::seats(app, guild_id)
        .await?
        .into_iter()
        .filter(|seat| seat.present)
        .collect();
    let selected = seats
        .iter()
        .find(|seat| seat.slot == view.bot)
        .or_else(|| seats.first())
        .map(|seat| PartySeat {
            guild_id,
            slot: seat.slot,
            application_id: seat.application_id,
            rating: slot_rating(seat.slot),
            name: seat.name.clone(),
        });

    let Some(current) = selected else {
        return Ok(PartyPage {
            seats,
            current: None,
            settings: PartySettings::empty(guild_id, 0),
            channels: Ok(Vec::new()),
            deck: None,
        });
    };

    let settings = settings::get(pool, guild_id, current.application_id)
        .await
        .map_err(|e| party_error(e, None))?;
    let channels = list_guild_channels(cx, guild).await.map_err(|e| e.to_string());

    let entries = deck::list(pool, guild_id, current.rating, view.kind)
        .await
        .map_err(|e| party_error(e, Some(view.kind)))?;
    let (global, guild_rows): (Vec<_>, Vec<_>) =
        entries.into_iter().partition(|entry| entry.source == Source::Global);

    let skip = view.page.saturating_sub(1).saturating_mul(DECK_PAGE_SIZE);
    let mut global_rows: Vec<DeckEntry> =
        global.into_iter().skip(skip).take(DECK_PAGE_SIZE + 1).collect();
    let has_next = global_rows.len() > DECK_PAGE_SIZE;
    global_rows.truncate(DECK_PAGE_SIZE);

    Ok(PartyPage {
        seats,
        current: Some(current),
        settings,
        channels,
        deck: Some(DeckPage {
            kind: view.kind,
            guild_rows,
            global_rows,
            page: view.page,
            has_next,
        }),
    })
}

pub async fn save_kinds(cx: &Cx, form: &KindsForm) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let pool = db_pool(cx)?;

    let disabled: Vec<PromptKind> = PromptKind::ALL
        .into_iter()
        .filter(|kind| !form.enabled.contains(kind))
        .collect();

    settings::set_disabled_kinds(pool, seat.guild_id, seat.application_id, &disabled)
        .await
        .map_err(|e| party_error(e, None))
}

pub async fn save_qotd(cx: &Cx, form: &QotdForm) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let pool = db_pool(cx)?;

    let channel = form
        .channel_id
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|id| *id != 0)
        .ok_or(EngagementError::QotdChannel)?;
    let hour = form
        .hour
        .trim()
        .parse::<i16>()
        .ok()
        .filter(|hour| (0..=23).contains(hour))
        .ok_or(EngagementError::QotdHour)?;

    let wanted = channel.to_string();
    let listed = list_guild_channels(cx, &form.guild).await?.iter().any(|info| {
        info.id == wanted
            && matches!(
                info.kind,
                ChannelType::GuildText | ChannelType::GuildAnnouncement
            )
    });
    if !listed {
        return Err(EngagementError::QotdChannel);
    }

    let channel =
        i64::try_from(channel).map_err(|_e| EngagementError::QotdChannel)?;

    settings::set_qotd(
        pool,
        seat.guild_id,
        seat.application_id,
        Some(channel),
        Some(hour),
    )
    .await
    .map_err(|e| party_error(e, None))
}

pub async fn qotd_off(cx: &Cx, form: &SeatForm) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let pool = db_pool(cx)?;

    let current = settings::get(pool, seat.guild_id, seat.application_id)
        .await
        .map_err(|e| party_error(e, None))?;

    settings::set_qotd(
        pool,
        seat.guild_id,
        seat.application_id,
        None,
        current.qotd_hour_utc,
    )
    .await
    .map_err(|e| party_error(e, None))
}

fn new_prompt(form: &PromptForm) -> NewPrompt {
    NewPrompt { body: form.body.clone(), trivia: form.trivia.clone() }
}

pub async fn add_prompt(cx: &Cx, form: &PromptForm) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let author = current_user_id(cx).await?;
    let pool = db_pool(cx)?;

    deck::add(pool, seat.guild_id, seat.rating, form.kind, new_prompt(form), author)
        .await
        .map_err(|e| party_error(e, Some(form.kind)))?;

    Ok(())
}

pub async fn edit_prompt(cx: &Cx, form: &PromptForm) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let author = current_user_id(cx).await?;
    let pool = db_pool(cx)?;
    let id = form.id.ok_or(EngagementError::MissingField("id"))?;

    deck::update(pool, seat.guild_id, seat.rating, id, new_prompt(form), author)
        .await
        .map_err(|e| party_error(e, Some(form.kind)))?;

    Ok(())
}

pub async fn replace_prompt(
    cx: &Cx,
    form: &PromptForm,
) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let author = current_user_id(cx).await?;
    let pool = db_pool(cx)?;
    let id = form.id.ok_or(EngagementError::MissingField("id"))?;

    deck::replace(pool, seat.guild_id, seat.rating, id, new_prompt(form), author)
        .await
        .map_err(|e| party_error(e, Some(form.kind)))?;

    Ok(())
}

pub async fn set_prompt_hidden(
    cx: &Cx,
    form: &PromptRefForm,
    hidden: bool,
) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let pool = db_pool(cx)?;

    deck::set_hidden(pool, seat.guild_id, seat.rating, form.id, hidden)
        .await
        .map_err(|e| party_error(e, Some(form.kind)))
}

pub async fn set_prompt_active(
    cx: &Cx,
    form: &PromptRefForm,
    active: bool,
) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let pool = db_pool(cx)?;

    deck::set_active(pool, seat.guild_id, seat.rating, form.id, active)
        .await
        .map_err(|e| party_error(e, Some(form.kind)))
}
