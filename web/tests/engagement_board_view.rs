//! The leaderboards page's view state: how an address reads, what replaces
//! what a board does not have, and the address each view has.

use contracts::board::MAX_PAGE;
use contracts::{BoardDef, BoardPeriod, ScopeKind, Unit};
use web::engagement::{BoardView, offered_scopes};
use zayden_app::applications::Slot;

const COINS: BoardDef = BoardDef {
    key: "test.coins",
    choice: "coins",
    label: "Coins",
    emoji: "",
    value_label: "Coins",
    prefix: "",
    unit: Unit::None,
    extra: &[],
    scopes: &[ScopeKind::Server, ScopeKind::Global],
    periods: &[BoardPeriod::All],
    note: None,
    empty: "",
    ranks_users: true,
};

static BOARDS: [BoardDef; 3] = [
    COINS,
    BoardDef {
        key: "test.counts",
        scopes: &[ScopeKind::Server, ScopeKind::Channel, ScopeKind::Global],
        periods: &[BoardPeriod::All, BoardPeriod::Month],
        ..COINS
    },
    BoardDef {
        key: "test.trivia",
        scopes: &[ScopeKind::Server],
        periods: &[BoardPeriod::All, BoardPeriod::Week, BoardPeriod::Month],
        ..COINS
    },
];

fn read(query: &str) -> BoardView {
    BoardView::parse(Some(query))
}

fn assert_resolves(query: &str, expected: BoardView) {
    let boards: Vec<_> = BOARDS.iter().collect();
    let shown = read(query).resolve(&boards).map(|(view, _)| view);
    assert_eq!(shown, Some(expected), "{query}");
}

fn on(board: &str) -> BoardView {
    BoardView { board: Some(board.to_owned()), ..BoardView::default() }
}

#[test]
fn the_bare_path_is_the_first_page_of_the_first_board_here() {
    let default = BoardView {
        bot: Slot::Zayden,
        board: None,
        scope: ScopeKind::Server,
        period: BoardPeriod::All,
        page: 1,
    };

    assert_eq!(BoardView::parse(None), default);
    assert_eq!(BoardView::default(), default);
    assert_eq!(read(""), default);
    assert_eq!(default.href("7"), "/guild/7/leaderboards");
}

#[test]
fn every_part_of_the_view_reads_from_the_query() {
    assert_eq!(
        read("page=3&period=month&scope=global&board=test.counts&bot=maria"),
        BoardView {
            bot: Slot::Maria,
            board: Some("test.counts".to_owned()),
            scope: ScopeKind::Global,
            period: BoardPeriod::Month,
            page: 3,
        }
    );
    assert_eq!(read("period=week").period, BoardPeriod::Week);
    assert_eq!(read("page=%33").page, 3);
    assert_eq!(read("board=test%2Ecoins"), on("test.coins"));
}

#[test]
fn only_exact_values_select_something_else_than_the_default() {
    for query in [
        "scope=Global",
        "scope=%20global",
        "scope=server",
        "scope=channel",
        "scope=",
        "period=Week",
        "period=all",
        "period=year",
        "bot=enzo",
        "bot=Maria",
        "guild=9",
        "scope&period&page&bot",
    ] {
        assert_eq!(read(query), BoardView::default(), "{query}");
    }
}

#[test]
fn a_repeated_key_reads_as_its_first_value() {
    assert_eq!(
        read(
            "page=2&page=3&scope=global&scope=x&board=a&board=b&bot=maria&bot=zayden\
             &period=week&period=month"
        ),
        BoardView {
            bot: Slot::Maria,
            board: Some("a".to_owned()),
            scope: ScopeKind::Global,
            period: BoardPeriod::Week,
            page: 2,
        }
    );
    assert_eq!(read("scope=x&scope=global"), BoardView::default());
}

#[test]
fn pages_stay_between_one_and_the_last_one_a_board_serves() {
    for (raw, page) in [
        ("1", 1),
        ("3", 3),
        ("%204%20", 4),
        ("0", 1),
        ("-5", 1),
        ("2.5", 1),
        ("abc", 1),
        ("", 1),
        ("10000", MAX_PAGE),
        ("10001", MAX_PAGE),
        ("4294967295", MAX_PAGE),
        ("99999999999999999999999", MAX_PAGE),
    ] {
        assert_eq!(read(&format!("page={raw}")).page, page, "{raw}");
    }
}

#[test]
fn an_unknown_board_falls_back_to_the_first_page_of_the_first_one() {
    assert_resolves("page=4", BoardView { page: 4, ..on("test.coins") });
    assert_resolves("board=nope&page=4", on("test.coins"));
    assert_resolves("board=nope&scope=global", BoardView {
        scope: ScopeKind::Global,
        ..on("test.coins")
    });
    assert_eq!(read("board=test.coins").resolve(&[]), None);
}

#[test]
fn a_scope_or_period_a_board_does_not_have_falls_back_to_its_default() {
    assert_resolves("board=test.coins&period=month&page=2", BoardView {
        page: 2,
        ..on("test.coins")
    });
    assert_resolves("board=test.trivia&scope=global&period=week", BoardView {
        period: BoardPeriod::Week,
        ..on("test.trivia")
    });
    assert_resolves("board=test.counts&period=week", on("test.counts"));

    let [coins, counts, trivia] = &BOARDS;
    let channel = BoardView { scope: ScopeKind::Channel, ..on("test.counts") };
    let (view, board) = channel.resolve(&[counts]).unwrap();
    assert_eq!((view, board), (on("test.counts"), counts));
    assert_eq!(offered_scopes(coins), [ScopeKind::Server, ScopeKind::Global]);
    assert_eq!(offered_scopes(counts), [ScopeKind::Server, ScopeKind::Global]);
    assert_eq!(offered_scopes(trivia), [ScopeKind::Server]);
}

#[test]
fn an_address_leaves_out_the_defaults() {
    for (view, query) in [
        (on("test.coins"), "?board=test.coins"),
        (
            BoardView { scope: ScopeKind::Global, page: 2, ..on("test.coins") },
            "?board=test.coins&scope=global&page=2",
        ),
        (BoardView { bot: Slot::Maria, ..BoardView::default() }, "?bot=maria"),
        (
            BoardView {
                bot: Slot::Maria,
                board: Some("test.trivia".to_owned()),
                scope: ScopeKind::Global,
                period: BoardPeriod::Week,
                page: 12,
            },
            "?bot=maria&board=test.trivia&scope=global&period=week&page=12",
        ),
        (
            BoardView { period: BoardPeriod::Month, ..BoardView::default() },
            "?period=month",
        ),
    ] {
        assert_eq!(view.href("7"), format!("/guild/7/leaderboards{query}"));
        assert_eq!(BoardView::parse(query.strip_prefix('?')), view, "{query}");
    }
}

#[test]
fn an_address_keeps_foreign_text_in_its_place() {
    let odd = on("a&scope=global#x y");

    assert_eq!(
        odd.href("7?scope=global"),
        "/guild/7%3Fscope%3Dglobal/leaderboards?board=a%26scope%3Dglobal%23x%20y"
    );
    let href = odd.href("7");
    assert_eq!(BoardView::parse(href.split_once('?').map(|(_, q)| q)), odd);
}

#[test]
fn switching_starts_from_page_one_and_keeps_the_rest() {
    let [coins, counts, trivia] = &BOARDS;
    let deep = BoardView {
        bot: Slot::Maria,
        scope: ScopeKind::Global,
        period: BoardPeriod::Month,
        page: 5,
        ..on("test.counts")
    };
    let first = BoardView { page: 1, ..deep.clone() };

    assert_eq!(deep.first(), first);
    assert_eq!(deep.on_board(counts), first);
    assert_eq!(deep.on_board(coins), BoardView {
        period: BoardPeriod::All,
        board: Some("test.coins".to_owned()),
        ..first
    });
    assert_eq!(deep.on_board(trivia), BoardView {
        scope: ScopeKind::Server,
        board: Some("test.trivia".to_owned()),
        ..first
    });
    assert_eq!(deep.with_scope(ScopeKind::Server), BoardView {
        scope: ScopeKind::Server,
        ..first.clone()
    });
    assert_eq!(deep.with_period(BoardPeriod::All), BoardView {
        period: BoardPeriod::All,
        ..first.clone()
    });
    assert_eq!(deep.with_bot(Slot::Zayden), BoardView {
        bot: Slot::Zayden,
        ..first
    });
}

#[test]
fn the_pager_follows_what_the_board_said() {
    let at = |page| BoardView { page, ..on("test.coins") };

    assert_eq!(at(1).previous(), None);
    assert_eq!(at(3).previous(), Some(at(2)));
    assert_eq!(at(1).next(false), None);
    assert_eq!(at(1).next(true), Some(at(2)));
    assert_eq!(at(MAX_PAGE).next(true), None);

    assert!(!at(1).shows_pager(false));
    assert!(at(1).shows_pager(true));
    assert!(at(2).shows_pager(false));
    assert!(at(2).shows_pager(true));
}
