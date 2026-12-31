use contracts::eligibility::RewardRules;
use contracts::{BoardDef, BoardPeriod, ScopeKind, StatInfo};
use jiff::civil::Date;
use leaderboard::podium::{self, MAX_PLACES, NewRule as NewPodiumRule};
use leaderboard::posts::{self, NewLive};
use milestones::badges::{self, GuildBadge, NewBadge};
use milestones::{BadgeError, rules};
use topcoat::context::Cx;
use twilight_model::channel::ChannelType;
use zayden_app::applications::Slot;

use super::boards::{
    Payout,
    RewardCatalog,
    any_board,
    any_stat,
    every_board,
    every_stat,
    member_names,
    offered_payouts,
    reward_catalog,
};
use super::counting::{flag, is_pro};
use super::error::EngagementError;
use super::form::form_args;
use super::party::{PartySeat, resolve_seat, slot_rating};
use super::roles::{ListedRoles, check_role, listed_roles};
use crate::auth::{
    ChannelInfo,
    GuildIds,
    RoleInfo,
    admin_guild_id,
    app_state,
    db_pool,
    guild_admin_context,
    list_guild_channels,
};
use crate::guild::editor;
use crate::guild::seat::{self, SeatView};

pub const MAX_THRESHOLD: i64 = 1_000_000_000_000;
/// Every name may take a request to Discord.
const NAMED_WINNERS: i16 = 3;

form_args! {
    MilestoneForm { guild, bot, stat, threshold, role_id, sticky }
}

form_args! {
    MilestoneRefForm { guild, bot, id }
}

form_args! {
    BadgeForm { guild, bot, stat, threshold, name, colour }
}

form_args! {
    BadgeRefForm { guild, bot, id }
}

form_args! {
    PodiumForm { guild, bot, board, channel_id, places, role_id, announce_channel_id }
}

form_args! {
    PodiumRefForm { guild, bot, id }
}

form_args! {
    LiveForm { guild, bot, board, scope, scope_channel_id, target_channel_id }
}

form_args! {
    PostRefForm { guild, bot, id }
}

form_args! {
    ResultsForm { guild, bot, payout, results_channel_id }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedMilestone {
    pub stat: StatInfo,
    pub threshold: i64,
    pub role_id: i64,
    pub sticky: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedBadge {
    pub stat: StatInfo,
    pub threshold: i64,
    /// 0xRRGGBB.
    pub colour: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedPodium {
    pub board: &'static BoardDef,
    pub period: BoardPeriod,
    pub channel_id: Option<i64>,
    pub places: i16,
    pub role_id: Option<i64>,
    pub announce_channel_id: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParsedLive {
    pub board: &'static BoardDef,
    pub period: BoardPeriod,
    pub scope: ScopeKind,
    pub scope_channel_id: Option<i64>,
    pub channel_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastWinners {
    /// The first day of the period.
    pub start: Date,
    /// Place, name and value, best first; the top `NAMED_WINNERS` only.
    pub places: Vec<(i16, String, i64)>,
    /// How many more there were.
    pub more: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodiumRow {
    pub rule: podium::Rule,
    pub winners: Option<LastWinners>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewardsPage {
    pub seats: Vec<SeatView>,
    /// `None` when no bot is in the server.
    pub current: Option<PartySeat>,
    pub pro: bool,
    pub catalog: RewardCatalog,
    pub payouts: &'static [Payout],
    /// How old an account has to be for this server's rewards.
    pub min_account_days: i16,
    pub milestones: Vec<rules::Rule>,
    pub badges: Vec<GuildBadge>,
    pub podium: Vec<PodiumRow>,
    pub live: Vec<posts::LivePost>,
    pub results: Vec<posts::ResultsPost>,
    pub channels: Result<Vec<ChannelInfo>, String>,
    /// The roles that can be picked.
    pub roles: Result<Vec<RoleInfo>, String>,
    pub unsafe_roles: Vec<RoleInfo>,
}

/// Why a saved rule or post does nothing at the moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pause {
    ModuleOff,
    NeedsPro,
}

impl Pause {
    #[must_use]
    pub const fn note(self) -> &'static str {
        match self {
            Self::ModuleOff => "Paused: turned off for this server",
            Self::NeedsPro => "Paused until the server has Zayden Pro",
        }
    }
}

impl RewardsPage {
    /// The goal in words, also for a stat whose module is off.
    #[must_use]
    pub fn goal(&self, stat: &str, threshold: i64) -> String {
        any_stat(stat).map_or_else(
            || format!("{stat} {threshold}"),
            |found| found.describe(threshold),
        )
    }

    #[must_use]
    pub fn board_label(&self, key: &str) -> String {
        any_board(key).map_or_else(
            || key.to_owned(),
            |(group, board)| board_name(group, board),
        )
    }

    #[must_use]
    pub fn stat_pause(&self, key: &str) -> Option<Pause> {
        let offered = self.catalog.stats.iter().any(|stat| stat.key == key);
        (!offered).then_some(Pause::ModuleOff)
    }

    #[must_use]
    pub fn board_pause(&self, key: &str) -> Option<Pause> {
        let offered = self.catalog.boards.iter().any(|(_, board)| board.key == key);
        (!offered).then_some(Pause::ModuleOff)
    }

    /// Like `board_pause`; winner rewards on some boards also need Pro.
    #[must_use]
    pub fn winner_pause(&self, key: &str) -> Option<Pause> {
        self.board_pause(key).or_else(|| {
            let paid = any_board(key)
                .is_some_and(|(_, board)| podium::paid_feature(board).is_some());
            (paid && !self.pro).then_some(Pause::NeedsPro)
        })
    }
}

/// "Deadlock: Squad", or just "Levels" when the group says the same.
#[must_use]
pub fn board_name(group: &str, board: &BoardDef) -> String {
    if group.eq_ignore_ascii_case(board.label) {
        return board.label.to_owned();
    }
    let mut letters = group.chars();
    let first = letters.next().map(|letter| letter.to_ascii_uppercase());
    let group: String = first.into_iter().chain(letters).collect();
    format!("{group}: {}", board.label)
}

fn optional_id(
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

fn row_id(raw: &str) -> Result<i64, EngagementError> {
    raw.trim()
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or(EngagementError::RewardMissing)
}

pub fn parse_threshold(raw: &str) -> Result<i64, EngagementError> {
    raw.trim()
        .parse::<i64>()
        .ok()
        .filter(|value| (1..=MAX_THRESHOLD).contains(value))
        .ok_or(EngagementError::RewardThreshold)
}

pub fn parse_places(raw: &str) -> Result<i16, EngagementError> {
    raw.trim()
        .parse::<i16>()
        .ok()
        .filter(|places| (1..=MAX_PLACES).contains(places))
        .ok_or(EngagementError::RewardPlaces)
}

/// A `#rrggbb` value, as a colour input sends it.
pub fn parse_colour(raw: &str) -> Result<i32, EngagementError> {
    raw.strip_prefix('#')
        .filter(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|hex| i32::from_str_radix(hex, 16).ok())
        .ok_or(EngagementError::BadgeColour)
}

/// The stat and what to reach on it. A yes/no stat takes no number.
fn parse_goal(
    stat: &str,
    threshold: &str,
    stats: &[StatInfo],
) -> Result<(StatInfo, i64), EngagementError> {
    let stat = *stats
        .iter()
        .find(|found| found.key == stat)
        .ok_or(EngagementError::RewardStat)?;
    let threshold = rules::goal(&stat, parse_threshold(threshold).ok())
        .ok_or(EngagementError::RewardThreshold)?;

    Ok((stat, threshold))
}

/// A `<board key>:<all|week|month>` value, for a board of `boards`.
pub fn parse_board(
    raw: &str,
    boards: &[(&'static str, &'static BoardDef)],
) -> Result<(&'static BoardDef, BoardPeriod), EngagementError> {
    let (key, period) = raw.split_once(':').ok_or(EngagementError::RewardBoard)?;
    let (_, board) = boards
        .iter()
        .find(|(_, board)| board.key == key)
        .ok_or(EngagementError::RewardBoard)?;
    let period = BoardPeriod::parse(period)
        .filter(|period| board.periods.contains(period))
        .ok_or(EngagementError::RewardBoard)?;

    Ok((board, period))
}

pub fn parse_milestone(
    form: &MilestoneForm,
    stats: &[StatInfo],
) -> Result<ParsedMilestone, EngagementError> {
    let (stat, threshold) = parse_goal(&form.stat, &form.threshold, stats)?;

    Ok(ParsedMilestone {
        stat,
        threshold,
        role_id: optional_id(&form.role_id, "role")?
            .ok_or(EngagementError::Invalid("role"))?,
        sticky: flag(&form.sticky)?,
    })
}

pub fn parse_badge(
    form: &BadgeForm,
    stats: &[StatInfo],
) -> Result<ParsedBadge, EngagementError> {
    let (stat, threshold) = parse_goal(&form.stat, &form.threshold, stats)?;

    Ok(ParsedBadge { stat, threshold, colour: parse_colour(&form.colour)? })
}

pub fn parse_podium(
    form: &PodiumForm,
    boards: &[(&'static str, &'static BoardDef)],
) -> Result<ParsedPodium, EngagementError> {
    let (board, period) = parse_board(&form.board, boards)?;
    if !board.ranks_users {
        return Err(EngagementError::RewardBoard);
    }
    let channel_id = optional_id(&form.channel_id, "channel")?;
    let scope =
        if channel_id.is_some() { ScopeKind::Channel } else { ScopeKind::Server };
    if !board.scopes.contains(&scope) {
        return Err(if channel_id.is_some() {
            EngagementError::RewardChannelBoard
        } else {
            EngagementError::RewardShape
        });
    }
    let places = parse_places(&form.places)?;
    let role_id = optional_id(&form.role_id, "role")?;
    let announce_channel_id = optional_id(&form.announce_channel_id, "channel")?;

    if period == BoardPeriod::All {
        if role_id.is_none() || announce_channel_id.is_some() {
            return Err(EngagementError::RewardAllTime);
        }
    } else if role_id.is_none() && announce_channel_id.is_none() {
        return Err(EngagementError::RewardNothing);
    }

    Ok(ParsedPodium {
        board,
        period,
        channel_id,
        places,
        role_id,
        announce_channel_id,
    })
}

pub fn parse_live(
    form: &LiveForm,
    boards: &[(&'static str, &'static BoardDef)],
) -> Result<ParsedLive, EngagementError> {
    let (board, period) = parse_board(&form.board, boards)?;
    let scope_channel_id = optional_id(&form.scope_channel_id, "channel")?;
    let scope = if scope_channel_id.is_some() {
        ScopeKind::Channel
    } else if form.scope == ScopeKind::Server.as_str() {
        ScopeKind::Server
    } else if form.scope == ScopeKind::Global.as_str() {
        ScopeKind::Global
    } else {
        return Err(EngagementError::RewardShape);
    };
    if !board.scopes.contains(&scope) {
        return Err(if scope == ScopeKind::Channel {
            EngagementError::RewardChannelBoard
        } else {
            EngagementError::RewardShape
        });
    }
    let channel_id = optional_id(&form.target_channel_id, "channel")?
        .ok_or(EngagementError::RewardTextChannel("target_channel_id"))?;

    Ok(ParsedLive { board, period, scope, scope_channel_id, channel_id })
}

/// The payout and its channel; `None` turns the post off.
pub fn parse_results(
    form: &ResultsForm,
    payouts: &[Payout],
) -> Result<(Payout, Option<i64>), EngagementError> {
    let payout = *payouts
        .iter()
        .find(|payout| payout.key == form.payout)
        .ok_or(EngagementError::Invalid("payout"))?;

    Ok((payout, optional_id(&form.results_channel_id, "channel")?))
}

async fn podium_rows(
    cx: &Cx,
    guild_id: i64,
    slot: Slot,
) -> Result<Vec<PodiumRow>, EngagementError> {
    let pool = db_pool(cx)?;
    let rules = podium::list(pool, guild_id, slot).await?;
    let winners = podium::last_winners(pool, guild_id, slot).await?;
    let (named, rest): (Vec<_>, Vec<_>) =
        winners.into_iter().partition(|winner| winner.place <= NAMED_WINNERS);
    let users: Vec<u64> =
        named.iter().map(|winner| winner.user_id.cast_unsigned()).collect();
    let names = member_names(cx, guild_id, &users).await?;

    Ok(rules
        .into_iter()
        .map(|rule| {
            let mine = || {
                named.iter().zip(&names).filter(|(winner, _)| winner.rule == rule.id)
            };
            let winners = mine().next().map(|(first, _)| LastWinners {
                start: first.start,
                places: mine()
                    .map(|(winner, name)| (winner.place, name.clone(), winner.value))
                    .collect(),
                more: rest.iter().filter(|winner| winner.rule == rule.id).count(),
            });
            PodiumRow { rule, winners }
        })
        .collect())
}

pub async fn load_rewards_page(
    cx: &Cx,
    guild: &str,
    bot: Slot,
) -> Result<RewardsPage, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;
    let app = app_state(cx)?;
    let pool = db_pool(cx)?;

    let seats: Vec<SeatView> = seat::seats(app, guild_id)
        .await?
        .into_iter()
        .filter(|seat| seat.present)
        .collect();
    let current =
        seats.iter().find(|seat| seat.slot == bot).or_else(|| seats.first()).map(
            |seat| PartySeat {
                guild_id,
                slot: seat.slot,
                application_id: seat.application_id,
                rating: slot_rating(seat.slot),
                name: seat.name.clone(),
            },
        );

    let Some(current) = current else {
        return Ok(RewardsPage {
            seats,
            current: None,
            pro: false,
            catalog: RewardCatalog { boards: Vec::new(), stats: Vec::new() },
            payouts: &[],
            min_account_days: 0,
            milestones: Vec::new(),
            badges: Vec::new(),
            podium: Vec::new(),
            live: Vec::new(),
            results: Vec::new(),
            channels: Ok(Vec::new()),
            roles: Ok(Vec::new()),
            unsafe_roles: Vec::new(),
        });
    };
    let slot = current.slot;

    let (roles, unsafe_roles) = match listed_roles(cx, guild_id).await {
        Ok(ListedRoles { assignable, unassignable }) => {
            (Ok(assignable), unassignable)
        },
        Err(error) => (Err(error.to_string()), Vec::new()),
    };

    Ok(RewardsPage {
        pro: is_pro(cx, guild_id).await,
        catalog: reward_catalog(app, guild_id, slot).await?,
        payouts: offered_payouts(app, guild_id, slot).await?,
        min_account_days: RewardRules::load(pool, guild_id).await?.min_account_days,
        milestones: rules::list(pool, guild_id, slot).await?,
        badges: badges::list(pool, guild_id, slot).await?,
        podium: podium_rows(cx, guild_id, slot).await?,
        live: posts::live(pool, guild_id, slot).await?,
        results: posts::results(pool, guild_id, slot).await?,
        channels: list_guild_channels(cx, guild).await.map_err(|e| e.to_string()),
        roles,
        unsafe_roles,
        seats,
        current: Some(current),
    })
}

async fn require_manage_roles(cx: &Cx, guild: &str) -> Result<(), EngagementError> {
    if guild_admin_context(cx, guild).await?.may_assign_roles {
        Ok(())
    } else {
        Err(EngagementError::RoleNeedManageRoles)
    }
}

async fn ensure_text_channel(
    cx: &Cx,
    guild: &str,
    channel: i64,
    field: &'static str,
) -> Result<(), EngagementError> {
    let id = channel.to_string();
    let usable = list_guild_channels(cx, guild).await?.iter().any(|found| {
        found.id == id
            && matches!(
                found.kind,
                ChannelType::GuildText | ChannelType::GuildAnnouncement
            )
    });

    if usable { Ok(()) } else { Err(EngagementError::RewardTextChannel(field)) }
}

pub async fn add_milestone(
    cx: &Cx,
    form: &MilestoneForm,
) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let catalog = reward_catalog(app_state(cx)?, seat.guild_id, seat.slot).await?;
    let parsed = parse_milestone(form, &catalog.stats)?;
    check_role(
        cx,
        &form.guild,
        seat.guild_id,
        seat.slot,
        parsed.role_id.cast_unsigned(),
    )
    .await?;

    let rule = rules::NewRule {
        stat: &parsed.stat,
        threshold: parsed.threshold,
        role_id: parsed.role_id,
        sticky: parsed.sticky,
    };
    let by = editor(cx).await?;
    let mut conn = db_pool(cx)?.acquire().await?;
    match rules::add(&mut conn, seat.guild_id, seat.slot, &rule, by).await? {
        rules::Added::Saved(_) => Ok(()),
        rules::Added::Exists => Err(EngagementError::RewardExists),
        rules::Added::Full => Err(EngagementError::RewardFull(rules::MAX_RULES)),
    }
}

pub async fn remove_milestone(
    cx: &Cx,
    form: &MilestoneRefForm,
) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let id = row_id(&form.id)?;
    require_manage_roles(cx, &form.guild).await?;
    let stats: Vec<_> = every_stat().collect();

    let by = editor(cx).await?;
    let mut conn = db_pool(cx)?.acquire().await?;
    if rules::remove(&mut conn, seat.guild_id, seat.slot, id, &stats, by).await? {
        Ok(())
    } else {
        Err(EngagementError::RewardMissing)
    }
}

fn badge_error(error: BadgeError) -> EngagementError {
    match error {
        BadgeError::Name => EngagementError::BadgeName,
        BadgeError::Colour => EngagementError::BadgeColour,
        BadgeError::Threshold => EngagementError::RewardThreshold,
        BadgeError::Exists => EngagementError::BadgeExists,
        BadgeError::Full => EngagementError::BadgesFull,
        BadgeError::Db(error) => error.into(),
    }
}

pub async fn add_badge(cx: &Cx, form: &BadgeForm) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let catalog = reward_catalog(app_state(cx)?, seat.guild_id, seat.slot).await?;
    let parsed = parse_badge(form, &catalog.stats)?;

    let badge = NewBadge {
        guild: seat.guild_id,
        slot: seat.slot,
        stat: &parsed.stat,
        threshold: parsed.threshold,
        name: &form.name,
        colour: parsed.colour,
    };
    let by = editor(cx).await?;
    let mut conn = db_pool(cx)?.acquire().await?;
    badges::add(&mut conn, &badge, by).await.map_err(badge_error)?;

    Ok(())
}

pub async fn remove_badge(
    cx: &Cx,
    form: &BadgeRefForm,
) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let id = row_id(&form.id)?;
    let stats: Vec<_> = every_stat().collect();

    let by = editor(cx).await?;
    let mut conn = db_pool(cx)?.acquire().await?;
    if badges::remove(&mut conn, seat.guild_id, seat.slot, id, &stats, by).await? {
        Ok(())
    } else {
        Err(EngagementError::RewardMissing)
    }
}

pub async fn add_podium(cx: &Cx, form: &PodiumForm) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let catalog = reward_catalog(app_state(cx)?, seat.guild_id, seat.slot).await?;
    let parsed = parse_podium(form, &catalog.boards)?;

    GuildIds::default()
        .channel(parsed.channel_id)
        .channel(parsed.announce_channel_id)
        .ensure_in(cx, seat.guild_id)
        .await?;
    if let Some(channel) = parsed.announce_channel_id {
        ensure_text_channel(cx, &form.guild, channel, "announce_channel_id").await?;
    }
    if let Some(role) = parsed.role_id {
        check_role(cx, &form.guild, seat.guild_id, seat.slot, role.cast_unsigned())
            .await?;
    }
    if podium::paid_feature(parsed.board).is_some()
        && !is_pro(cx, seat.guild_id).await
    {
        return Err(EngagementError::RewardPro);
    }

    let rule = NewPodiumRule {
        board: parsed.board,
        channel_id: parsed.channel_id,
        period: parsed.period,
        places: parsed.places,
        role_id: parsed.role_id,
        announce_channel_id: parsed.announce_channel_id,
    };
    let by = editor(cx).await?;
    let mut conn = db_pool(cx)?.acquire().await?;
    match podium::add(&mut conn, seat.guild_id, seat.slot, &rule, by).await? {
        podium::Added::Saved(_) => Ok(()),
        podium::Added::Exists => Err(EngagementError::RewardExists),
        podium::Added::Full => Err(EngagementError::RewardFull(podium::MAX_RULES)),
        podium::Added::Invalid => Err(EngagementError::RewardBoard),
    }
}

pub async fn remove_podium(
    cx: &Cx,
    form: &PodiumRefForm,
) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let pool = db_pool(cx)?;
    let id = row_id(&form.id)?;

    let rule = podium::list(pool, seat.guild_id, seat.slot)
        .await?
        .into_iter()
        .find(|rule| rule.id == id)
        .ok_or(EngagementError::RewardMissing)?;
    if rule.role_id.is_some() {
        require_manage_roles(cx, &form.guild).await?;
    }

    let boards: Vec<_> = every_board().collect();

    let by = editor(cx).await?;
    let mut conn = pool.acquire().await?;
    if podium::remove(&mut conn, seat.guild_id, seat.slot, id, &boards, by).await? {
        Ok(())
    } else {
        Err(EngagementError::RewardMissing)
    }
}

pub async fn add_live(cx: &Cx, form: &LiveForm) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let catalog = reward_catalog(app_state(cx)?, seat.guild_id, seat.slot).await?;
    let parsed = parse_live(form, &catalog.boards)?;

    GuildIds::default()
        .channel(parsed.scope_channel_id)
        .channel(Some(parsed.channel_id))
        .ensure_in(cx, seat.guild_id)
        .await?;
    ensure_text_channel(cx, &form.guild, parsed.channel_id, "target_channel_id")
        .await?;

    let post = NewLive {
        board: parsed.board,
        scope: parsed.scope,
        scope_channel_id: parsed.scope_channel_id,
        period: parsed.period,
        channel_id: parsed.channel_id,
    };
    let by = editor(cx).await?;
    let mut conn = db_pool(cx)?.acquire().await?;
    match posts::add_live(&mut conn, seat.guild_id, seat.slot, &post, by).await? {
        podium::Added::Saved(_) => Ok(()),
        podium::Added::Exists => Err(EngagementError::RewardExists),
        podium::Added::Full => Err(EngagementError::RewardFull(posts::MAX_LIVE)),
        podium::Added::Invalid => Err(EngagementError::RewardShape),
    }
}

pub async fn remove_live(
    cx: &Cx,
    form: &PostRefForm,
) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let id = row_id(&form.id)?;
    let names: Vec<_> =
        every_board().map(|board| (board.key, board.label)).collect();

    let by = editor(cx).await?;
    let mut conn = db_pool(cx)?.acquire().await?;
    if posts::remove(&mut conn, seat.guild_id, seat.slot, id, &names, by).await? {
        Ok(())
    } else {
        Err(EngagementError::RewardMissing)
    }
}

pub async fn save_results(
    cx: &Cx,
    form: &ResultsForm,
) -> Result<(), EngagementError> {
    let seat = resolve_seat(cx, &form.guild, &form.bot).await?;
    let pool = db_pool(cx)?;
    let payouts = offered_payouts(app_state(cx)?, seat.guild_id, seat.slot).await?;
    let (payout, channel) = parse_results(form, payouts)?;

    let Some(channel) = channel else {
        let posted = posts::results(pool, seat.guild_id, seat.slot).await?;
        let Some(post) = posted.iter().find(|post| post.payout == payout.key) else {
            return Ok(());
        };
        let by = editor(cx).await?;
        let mut conn = pool.acquire().await?;
        let names = [(payout.key, payout.label)];
        posts::remove(&mut conn, seat.guild_id, seat.slot, post.id, &names, by)
            .await?;
        return Ok(());
    };

    GuildIds::default().channel(Some(channel)).ensure_in(cx, seat.guild_id).await?;
    ensure_text_channel(cx, &form.guild, channel, "results_channel_id").await?;

    let by = editor(cx).await?;
    let mut conn = pool.acquire().await?;
    posts::set_results(
        &mut conn,
        seat.guild_id,
        seat.slot,
        posts::Payout { key: payout.key, period: payout.period, name: payout.label },
        channel,
        by,
    )
    .await?;

    Ok(())
}
