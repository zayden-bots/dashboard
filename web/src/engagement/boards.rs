use std::sync::{Arc, LazyLock};

use ::levels::LevelsBoards;
use ::party::PartyBoards;
use arcade::ArcadeBoards;
use contracts::{
    BoardDef,
    BoardProvider,
    BoardQuery,
    Entry,
    Place,
    ScopeKind,
    Subject,
};
use counting::CountingBoards;
use counting::state::CountingState;
use futures_util::future::join_all;
use gambling::GamblingBoards;
use jellyfin::JellyfinBoards;
use topcoat::context::Cx;
use twilight_http::Client;
use twilight_model::id::Id;
use twilight_model::user::User;
use zayden_app::applications::Slot;
use zayden_app::modules::ModuleStates;
use zayden_core::paginate::PAGE_SIZE;

use super::board_view::BoardView;
use super::display::channel_label;
use super::error::{EngagementError, server_err};
use super::parse::guild_ref;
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

struct BoardSource {
    module: &'static str,
    slots: &'static [Slot],
    provider: Arc<dyn BoardProvider>,
}

static CATALOG: LazyLock<Vec<BoardSource>> = LazyLock::new(|| {
    let zayden = |module, provider: Arc<dyn BoardProvider>| BoardSource {
        module,
        slots: &[ZAYDEN_ONLY],
        provider,
    };

    vec![
        zayden("levels", Arc::new(LevelsBoards)),
        zayden("gambling", Arc::new(GamblingBoards)),
        zayden(
            "counting",
            Arc::new(CountingBoards::new(Arc::new(CountingState::new()))),
        ),
        zayden("arcade", Arc::new(ArcadeBoards)),
        BoardSource {
            module: "party",
            slots: &Slot::ALL,
            provider: Arc::new(PartyBoards),
        },
        zayden("jellyfin", Arc::new(JellyfinBoards)),
    ]
});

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

fn boards_of(sources: &[&'static BoardSource]) -> Vec<&'static BoardDef> {
    sources.iter().flat_map(|source| source.provider.boards()).collect()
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
        let found: Vec<_> = sources(&states, seat.slot).collect();
        let resolved = view.with_bot(seat.slot).resolve(&boards_of(&found));
        if let Some((view, _)) = resolved {
            bots.push(BotTab { slot: seat.slot, name: seat.name, view });
        }
        if seat.slot == view.bot {
            offered = found;
        }
    }

    let Some((view, board)) = view.resolve(&boards_of(&offered)) else {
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
        .map(|source| GroupTab {
            name: source.provider.group().name,
            boards: source.provider.boards(),
        })
        .collect();
    let provider = offered
        .iter()
        .map(|source| &source.provider)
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

    let first = u64::from(view.page.saturating_sub(1)) * u64::from(PAGE_SIZE) + 1;
    Ok(join_all((first..).zip(entries).map(|(rank, entry)| {
        name_row(state, local.as_ref(), &channels, rank, entry)
    }))
    .await)
}

async fn name_row(
    state: &WebState,
    local: Option<&(u64, Arc<Client>)>,
    channels: &[ChannelInfo],
    rank: u64,
    entry: Entry,
) -> BoardRow {
    let (subject, label, avatar) = match entry.subject {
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
