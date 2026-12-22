use std::fmt::Write as _;
use std::num::IntErrorKind;
use std::str::FromStr;

use contracts::board::MAX_PAGE;
use contracts::{BoardDef, BoardPeriod, ScopeKind};
use topcoat::context::Cx;
use topcoat::router::request::uri;
use url::form_urlencoded;
use zayden_app::applications::Slot;

use crate::guild::seat::bot_param;
use crate::nav::path_segment;

const GLOBAL: &str = "global";
const WEEK: &str = "week";
const MONTH: &str = "month";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardView {
    pub bot: Slot,
    /// A `BoardDef::key`; `None` is the first board the bot offers.
    pub board: Option<String>,
    pub scope: ScopeKind,
    pub period: BoardPeriod,
    pub page: u32,
}

impl Default for BoardView {
    fn default() -> Self {
        Self {
            bot: Slot::Zayden,
            board: None,
            scope: ScopeKind::Server,
            period: BoardPeriod::All,
            page: 1,
        }
    }
}

fn parse_page(raw: &str) -> u32 {
    match raw.trim().parse::<u32>() {
        Ok(page) => page.clamp(1, MAX_PAGE),
        Err(error) if *error.kind() == IntErrorKind::PosOverflow => MAX_PAGE,
        Err(_) => 1,
    }
}

fn pick<T: Copy + PartialEq>(offered: &[T], wanted: T) -> Option<T> {
    if offered.contains(&wanted) { Some(wanted) } else { offered.first().copied() }
}

/// The scopes the dashboard shows: a channel board has no channel to pick here.
#[must_use]
pub fn offered_scopes(board: &BoardDef) -> Vec<ScopeKind> {
    board
        .scopes
        .iter()
        .copied()
        .filter(|scope| *scope != ScopeKind::Channel)
        .collect()
}

impl BoardView {
    #[must_use]
    pub fn from_request(cx: &Cx) -> Self {
        Self::parse(uri(cx).query())
    }

    #[must_use]
    pub fn parse(query: Option<&str>) -> Self {
        let (mut bot, mut board, mut scope) = (None, None, None);
        let (mut period, mut page) = (None, None);

        for (key, value) in
            form_urlencoded::parse(query.unwrap_or_default().as_bytes())
        {
            match key.as_ref() {
                "bot" if bot.is_none() => bot = Some(value),
                "board" if board.is_none() => board = Some(value),
                "scope" if scope.is_none() => scope = Some(value),
                "period" if period.is_none() => period = Some(value),
                "page" if page.is_none() => page = Some(value),
                _ => {},
            }
        }

        Self {
            bot: bot
                .and_then(|raw| Slot::from_str(&raw).ok())
                .unwrap_or(Slot::Zayden),
            board: board.map(Into::into),
            scope: if scope.as_deref() == Some(GLOBAL) {
                ScopeKind::Global
            } else {
                ScopeKind::Server
            },
            period: match period.as_deref() {
                Some(WEEK) => BoardPeriod::Week,
                Some(MONTH) => BoardPeriod::Month,
                _ => BoardPeriod::All,
            },
            page: page.map_or(1, |raw| parse_page(&raw)),
        }
    }

    /// This view with everything `boards` cannot show replaced, and the board
    /// it shows. `None` when there is nothing to show.
    #[must_use]
    pub fn resolve(
        &self,
        boards: &[&'static BoardDef],
    ) -> Option<(Self, &'static BoardDef)> {
        let named = self
            .board
            .as_deref()
            .and_then(|key| boards.iter().find(|board| board.key == key));
        let board = *named.or_else(|| boards.first())?;
        // A page number belongs to the board it was asked for.
        let page =
            if named.is_none() && self.board.is_some() { 1 } else { self.page };

        Some((self.fit(board, page)?, board))
    }

    fn fit(&self, board: &BoardDef, page: u32) -> Option<Self> {
        Some(Self {
            bot: self.bot,
            board: Some(board.key.to_owned()),
            scope: pick(&offered_scopes(board), self.scope)?,
            period: pick(board.periods, self.period)?,
            page,
        })
    }

    #[must_use]
    pub fn href(&self, guild_id: &str) -> String {
        let mut href = format!("/guild/{}/leaderboards", path_segment(guild_id));
        let mut separator = '?';
        let mut push = |name: &str, value: &str| {
            let _ = write!(href, "{separator}{name}={}", path_segment(value));
            separator = '&';
        };

        if let Some(bot) = bot_param(self.bot) {
            push("bot", bot);
        }
        if let Some(board) = &self.board {
            push("board", board);
        }
        if self.scope == ScopeKind::Global {
            push("scope", GLOBAL);
        }
        match self.period {
            BoardPeriod::All => {},
            BoardPeriod::Week => push("period", WEEK),
            BoardPeriod::Month => push("period", MONTH),
        }
        if self.page > 1 {
            push("page", &self.page.to_string());
        }

        href
    }

    /// The first page of `board`, in the same scope and period if it has them.
    #[must_use]
    pub fn on_board(&self, board: &BoardDef) -> Self {
        self.fit(board, 1).unwrap_or_default()
    }

    #[must_use]
    pub fn with_bot(&self, bot: Slot) -> Self {
        Self { bot, page: 1, ..self.clone() }
    }

    #[must_use]
    pub fn with_scope(&self, scope: ScopeKind) -> Self {
        Self { scope, page: 1, ..self.clone() }
    }

    #[must_use]
    pub fn with_period(&self, period: BoardPeriod) -> Self {
        Self { period, page: 1, ..self.clone() }
    }

    #[must_use]
    pub fn first(&self) -> Self {
        Self { page: 1, ..self.clone() }
    }

    #[must_use]
    pub fn previous(&self) -> Option<Self> {
        (self.page > 1).then(|| Self { page: self.page - 1, ..self.clone() })
    }

    #[must_use]
    pub fn next(&self, has_next: bool) -> Option<Self> {
        (has_next && self.page < MAX_PAGE)
            .then(|| Self { page: self.page + 1, ..self.clone() })
    }

    #[must_use]
    pub const fn shows_pager(&self, has_next: bool) -> bool {
        self.page > 1 || has_next
    }
}
