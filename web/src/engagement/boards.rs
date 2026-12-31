use std::collections::HashSet;
use std::sync::{Arc, LazyLock};

use ::deadlock::board as deadlock_boards;
use ::levels::{LevelsBoards, LevelsStats};
use ::party::{PARTY_BOARDS, PARTY_STATS};
use arcade::{ARCADE_BOARDS, ARCADE_STATS};
use contracts::privacy::{LEADERBOARDS, allowed};
use contracts::{
    BoardDef,
    BoardGroup,
    BoardPeriod,
    BoardProvider,
    BoardQuery,
    Entry,
    PeriodClose,
    Place,
    ScopeKind,
    StatInfo,
    StatSource,
    Subject,
};
use counting::CountingBoards;
use counting::state::CountingState;
use counting::stats::CountingStats;
use discover::{CHESS_BOARDS, CHESS_STATS};
use futures_util::future::join_all;
use gambling::{GamblingBoards, LottoDraw, WeeklyGems};
use jellyfin::{JELLYFIN_BOARDS, JELLYFIN_STATS};
use leaderboard::privacy::HIDDEN;
use sqlx::PgPool;
use ticket::UserId;
use topcoat::context::Cx;
use tracing::error;
use twilight_http::Client;
use twilight_model::id::Id;
use twilight_model::user::User;
use verify::VerifyStats;
use zayden_app::applications::Slot;
use zayden_app::modules::ModuleStates;
use zayden_app::state::AppState as ZaydenAppState;
use zayden_core::paginate::PAGE_SIZE;

use super::board_view::BoardView;
use super::display::channel_label;
use super::error::{EngagementError, server_err};
use super::parse::{guild_ref, usable_id};
use crate::auth::{
    ChannelInfo,
    admin_guild_id,
    app_state,
    db_pool,
    guild_client,
    list_guild_channels,
    web_state,
};
use crate::guild::seat::{self, ZAYDEN_ONLY};
use crate::state::{DiscordState, MemberCard, WebState};

struct Boards {
    group: &'static BoardGroup,
    defs: &'static [BoardDef],
    /// `None` when the dashboard can't run the module's queries.
    provider: Option<Arc<dyn BoardProvider>>,
}

struct BoardSource {
    module: &'static str,
    slots: &'static [Slot],
    /// `None` for a module that has stats and no board.
    boards: Option<Boards>,
    stats: &'static [StatInfo],
}

impl BoardSource {
    fn served(
        module: &'static str,
        slots: &'static [Slot],
        provider: Arc<dyn BoardProvider>,
        stats: &'static [StatInfo],
    ) -> Self {
        let boards = Boards {
            group: provider.group(),
            defs: provider.boards(),
            provider: Some(provider),
        };
        Self { module, slots, boards: Some(boards), stats }
    }
}

static CATALOG: LazyLock<Vec<BoardSource>> = LazyLock::new(|| {
    const ZAYDEN: &[Slot] = &[ZAYDEN_ONLY];
    let counting = CountingBoards::new(Arc::new(CountingState::new()));

    vec![
        BoardSource::served(
            "levels",
            ZAYDEN,
            Arc::new(LevelsBoards),
            LevelsStats.stats(),
        ),
        BoardSource::served("gambling", ZAYDEN, Arc::new(GamblingBoards), &[]),
        BoardSource::served(
            "counting",
            ZAYDEN,
            Arc::new(counting),
            CountingStats.stats(),
        ),
        BoardSource::served(
            "arcade",
            ZAYDEN,
            Arc::new(ARCADE_BOARDS),
            ARCADE_STATS.stats(),
        ),
        BoardSource::served(
            "party",
            &Slot::ALL,
            Arc::new(PARTY_BOARDS),
            PARTY_STATS.stats(),
        ),
        BoardSource::served(
            "jellyfin",
            ZAYDEN,
            Arc::new(JELLYFIN_BOARDS),
            JELLYFIN_STATS.stats(),
        ),
        BoardSource::served(
            "discover",
            ZAYDEN,
            Arc::new(CHESS_BOARDS),
            CHESS_STATS.stats(),
        ),
        BoardSource {
            module: "deadlock",
            slots: ZAYDEN,
            boards: Some(Boards {
                group: &deadlock_boards::GROUP,
                defs: &deadlock_boards::BOARDS,
                provider: None,
            }),
            stats: &[],
        },
        BoardSource {
            module: "verify",
            slots: ZAYDEN,
            boards: None,
            stats: VerifyStats.stats(),
        },
    ]
});

/// What a server can reward with the bot's modules that are on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewardCatalog {
    /// Each board with the name of its group.
    pub boards: Vec<(&'static str, &'static BoardDef)>,
    pub stats: Vec<StatInfo>,
}

/// A payout that a server can hear about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Payout {
    pub label: &'static str,
    /// The `PeriodClose::key`.
    pub key: &'static str,
    pub period: BoardPeriod,
}

static PAYOUTS: LazyLock<[Payout; 2]> = LazyLock::new(|| {
    let payout = |label, close: &dyn PeriodClose| Payout {
        label,
        key: close.key(),
        period: close.period(),
    };

    [payout("Weekly Higher or Lower", &WeeklyGems), payout("Lottery", &LottoDraw)]
});

pub(super) async fn reward_catalog(
    app: &ZaydenAppState,
    guild_id: i64,
    slot: Slot,
) -> Result<RewardCatalog, EngagementError> {
    let states = app.modules.states(guild_id, slot).await?;
    let mut catalog = RewardCatalog { boards: Vec::new(), stats: Vec::new() };
    for source in sources(&states, slot) {
        if let Some(boards) = &source.boards {
            catalog
                .boards
                .extend(boards.defs.iter().map(|board| (boards.group.name, board)));
        }
        catalog.stats.extend_from_slice(source.stats);
    }

    Ok(catalog)
}

pub(super) async fn offered_payouts(
    app: &ZaydenAppState,
    guild_id: i64,
    slot: Slot,
) -> Result<&'static [Payout], EngagementError> {
    let states = app.modules.states(guild_id, slot).await?;
    let offered = sources(&states, slot).any(|source| source.module == "gambling");

    Ok(if offered { PAYOUTS.as_slice() } else { &[] })
}

/// The board with this key and its group, whether its module is on or not.
pub(super) fn any_board(key: &str) -> Option<(&'static str, &'static BoardDef)> {
    CATALOG.iter().filter_map(|source| source.boards.as_ref()).find_map(|boards| {
        let board = boards.defs.iter().find(|board| board.key == key)?;
        Some((boards.group.name, board))
    })
}

pub(super) fn any_stat(key: &str) -> Option<StatInfo> {
    every_stat().find(|stat| stat.key == key)
}

pub(super) fn every_stat() -> impl Iterator<Item = StatInfo> {
    CATALOG.iter().flat_map(|source| source.stats).copied()
}

pub(super) fn every_board() -> impl Iterator<Item = &'static BoardDef> {
    CATALOG.iter().filter_map(|source| source.boards.as_ref()).flat_map(|b| b.defs)
}

/// One bot's address on the page, on the board closest to the current one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotTab {
    pub slot: Slot,
    pub name: String,
    pub view: BoardView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupTab {
    pub name: &'static str,
    pub boards: &'static [BoardDef],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubjectKind {
    Member,
    Channel,
    Server,
}

impl SubjectKind {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Member => "Member",
            Self::Channel => "Channel",
            Self::Server => "Server",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardRow {
    pub rank: u64,
    pub subject: SubjectKind,
    pub label: String,
    pub avatar: Option<String>,
    pub value: i64,
    pub extra: Vec<i64>,
    /// Shown instead of the value with its prefix and unit.
    pub text: Option<String>,
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardsPage {
    /// The view that is shown, after the fallbacks.
    pub view: BoardView,
    /// The bots in the server that have a board to show.
    pub bots: Vec<BotTab>,
    pub groups: Vec<GroupTab>,
    /// `None` when the selected bot has no board here.
    pub board: Option<&'static BoardDef>,
    pub rows: Vec<BoardRow>,
    pub has_next: bool,
}

fn sources(
    states: &ModuleStates,
    slot: Slot,
) -> impl Iterator<Item = &'static BoardSource> {
    CATALOG.iter().filter(move |source| {
        source.slots.contains(&slot) && states.get(source.module) != Some(&false)
    })
}

fn defs_of(offered: &[&'static Boards]) -> Vec<&'static BoardDef> {
    offered.iter().flat_map(|boards| boards.defs).collect()
}

/// Needs guild admin access for every scope, the global one included.
pub async fn load_boards(
    cx: &Cx,
    guild: &str,
    view: &BoardView,
) -> Result<BoardsPage, EngagementError> {
    let guild_id = admin_guild_id(cx, guild).await?;
    let app = app_state(cx)?;

    let mut bots = Vec::new();
    let mut offered = Vec::new();
    for seat in seat::seats(app, guild_id).await? {
        if !seat.present {
            continue;
        }
        let states = app.modules.states(guild_id, seat.slot).await?;
        let found: Vec<_> = sources(&states, seat.slot)
            .filter_map(|source| source.boards.as_ref())
            .filter(|boards| boards.provider.is_some())
            .collect();
        let resolved = view.with_bot(seat.slot).resolve(&defs_of(&found));
        if let Some((view, _)) = resolved {
            bots.push(BotTab { slot: seat.slot, name: seat.name, view });
        }
        if seat.slot == view.bot {
            offered = found;
        }
    }

    let Some((view, board)) = view.resolve(&defs_of(&offered)) else {
        return Ok(BoardsPage {
            view: view.clone(),
            bots,
            groups: Vec::new(),
            board: None,
            rows: Vec::new(),
            has_next: false,
        });
    };
    let groups = offered
        .iter()
        .map(|boards| GroupTab { name: boards.group.name, boards: boards.defs })
        .collect();
    let provider = offered
        .iter()
        .filter_map(|boards| boards.provider.as_ref())
        .find(|provider| provider.boards().contains(board))
        .ok_or(EngagementError::Invalid("board"))?;

    let place = match view.scope {
        ScopeKind::Global => Place::Global,
        ScopeKind::Server | ScopeKind::Channel => {
            Place::Server(guild_ref(guild_id)?)
        },
    };
    let page = provider
        .page(db_pool(cx)?, &BoardQuery {
            slot: view.bot,
            board,
            place,
            period: view.period,
            start: None,
            page: view.page,
        })
        .await
        .map_err(server_err)?;
    let rows = name_rows(cx, guild, guild_id, &view, page.entries).await?;

    Ok(BoardsPage {
        view,
        bots,
        groups,
        board: Some(board),
        rows,
        has_next: page.has_next,
    })
}

/// Who may be shown by name; nobody when their choices can't be read.
async fn named(pool: &PgPool, users: &[UserId]) -> HashSet<UserId> {
    allowed(pool, &LEADERBOARDS, users).await.unwrap_or_else(|error| {
        error!(%error, "leaderboard privacy unreadable; hiding every member");
        HashSet::new()
    })
}

async fn name_rows(
    cx: &Cx,
    guild: &str,
    guild_id: i64,
    view: &BoardView,
    entries: Vec<Entry>,
) -> Result<Vec<BoardRow>, EngagementError> {
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    let state = web_state(cx)?;
    let local = match view.scope {
        ScopeKind::Global => None,
        ScopeKind::Server | ScopeKind::Channel => {
            Some((guild_id.cast_unsigned(), guild_client(cx, guild_id).await?))
        },
    };
    let channels =
        if entries.iter().any(|e| matches!(e.subject, Subject::Channel(_))) {
            list_guild_channels(cx, guild).await.unwrap_or_default()
        } else {
            Vec::new()
        };

    let users: Vec<UserId> = entries
        .iter()
        .filter_map(|entry| match entry.subject {
            Subject::User(id) => Some(id),
            Subject::Channel(_) | Subject::Guild(_) => None,
        })
        .collect();
    let named = named(db_pool(cx)?, &users).await;

    let names =
        Names { state, local: local.as_ref(), channels: &channels, named: &named };
    let first = u64::from(view.page.saturating_sub(1)) * u64::from(PAGE_SIZE) + 1;
    Ok(join_all(
        (first..).zip(entries).map(|(rank, entry)| name_row(names, rank, entry)),
    )
    .await)
}

#[derive(Clone, Copy)]
struct Names<'a> {
    state: &'a WebState,
    local: Option<&'a (u64, Arc<Client>)>,
    channels: &'a [ChannelInfo],
    named: &'a HashSet<UserId>,
}

async fn name_row(names: Names<'_>, rank: u64, entry: Entry) -> BoardRow {
    let Names { state, local, channels, named } = names;
    let (subject, label, avatar) = match entry.subject {
        Subject::User(id) if !named.contains(&id) => {
            (SubjectKind::Member, HIDDEN.to_owned(), None)
        },
        Subject::User(id) => {
            let card = member_card(&state.discord, local, id.get()).await;
            (SubjectKind::Member, card.name, card.avatar)
        },
        Subject::Channel(id) => (
            SubjectKind::Channel,
            channel_label(channels, &id.get().to_string()),
            None,
        ),
        Subject::Guild(id) => {
            (SubjectKind::Server, server_name(state, id.get()).await, None)
        },
    };

    BoardRow {
        rank,
        subject,
        label,
        avatar,
        value: entry.value,
        extra: entry.extra,
        text: entry.text,
        live: entry.live,
    }
}

fn card(nick: Option<String>, user: User) -> MemberCard {
    let avatar = user.avatar.map(|hash| {
        format!("https://cdn.discordapp.com/avatars/{}/{hash}.png", user.id)
    });
    let name = nick.or(user.global_name).unwrap_or(user.name);

    MemberCard { name, avatar }
}

async fn fetch_member(http: &Client, guild: u64, user: u64) -> Option<MemberCard> {
    let member = http
        .guild_member(Id::new_checked(guild)?, Id::new_checked(user)?)
        .await
        .ok()?
        .model()
        .await
        .ok()?;

    Some(card(member.nick, member.user))
}

async fn fetch_user(http: &Client, user: u64) -> Option<MemberCard> {
    let user = http.user(Id::new_checked(user)?).await.ok()?.model().await.ok()?;

    Some(card(None, user))
}

async fn member_card(
    discord: &DiscordState,
    local: Option<&(u64, Arc<Client>)>,
    user: u64,
) -> MemberCard {
    let key = (local.map(|(guild, _)| *guild), user);
    if let Some(card) = discord.member_cards.get(&key).await {
        return card;
    }

    let member = match local {
        Some((guild, http)) => fetch_member(http, *guild, user).await,
        None => None,
    };
    let found = match member {
        Some(card) => Some(card),
        None => fetch_user(&discord.http, user).await,
    };

    match found {
        Some(card) => {
            discord.member_cards.insert(key, card.clone()).await;
            card
        },
        None => MemberCard { name: format!("User {user}"), avatar: None },
    }
}

/// The names of members of this server, in the order asked for.
pub(super) async fn member_names(
    cx: &Cx,
    guild_id: i64,
    users: &[u64],
) -> Result<Vec<String>, EngagementError> {
    if users.is_empty() {
        return Ok(Vec::new());
    }
    let state = web_state(cx)?;
    let local = (guild_id.cast_unsigned(), guild_client(cx, guild_id).await?);
    let ids: Vec<UserId> = users
        .iter()
        .filter_map(|&user| usable_id("user id", user).ok())
        .map(|id| UserId::new(id.get()))
        .collect();
    let named: HashSet<u64> =
        named(db_pool(cx)?, &ids).await.into_iter().map(UserId::get).collect();

    Ok(join_all(users.iter().map(async |&user| {
        if named.contains(&user) {
            member_card(&state.discord, Some(&local), user).await.name
        } else {
            HIDDEN.to_owned()
        }
    }))
    .await)
}

async fn fetch_server(state: &WebState, guild: u64) -> Option<String> {
    let http = state.guild_client(guild.cast_signed()).await;
    let server =
        http.guild(Id::new_checked(guild)?).await.ok()?.model().await.ok()?;

    Some(server.name)
}

async fn server_name(state: &WebState, guild: u64) -> String {
    if let Some(name) = state.discord.server_names.get(&guild).await {
        return name;
    }

    match fetch_server(state, guild).await {
        Some(name) => {
            state.discord.server_names.insert(guild, name.clone()).await;
            name
        },
        None => "Unknown server".to_owned(),
    }
}
