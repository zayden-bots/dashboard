use std::sync::Arc;

use contracts::{BoardDef, BoardPeriod, BoardProvider, ScopeKind, StatInfo, Unit};
use counting::CountingBoards;
use counting::state::CountingState;
use gambling::GamblingBoards;
use party::PARTY_BOARDS;
use web::app::guild::guild_id::engagement::reward_actions;
use web::engagement::EngagementError;
use web::engagement::boards::Payout;
use web::engagement::rewards::{
    LiveForm,
    MAX_THRESHOLD,
    MilestoneForm,
    MilestoneRefForm,
    PodiumForm,
    PodiumRefForm,
    PostRefForm,
    ResultsForm,
    parse_board,
    parse_live,
    parse_milestone,
    parse_places,
    parse_podium,
    parse_results,
    parse_threshold,
};

static CHANNEL_ONLY: BoardDef = BoardDef {
    key: "test.channel",
    choice: "channel",
    label: "Channel only",
    emoji: "#",
    value_label: "Points",
    prefix: "",
    unit: Unit::None,
    extra: &[],
    scopes: &[ScopeKind::Channel],
    periods: &[BoardPeriod::Week],
    note: None,
    empty: "",
    ranks_users: true,
};

const STATS: &[StatInfo] = &[StatInfo {
    key: "counting.counts",
    label: "Counts",
    prefix: "",
    suffix: " counts",
}];

fn catalog() -> Vec<(&'static str, &'static BoardDef)> {
    let counting = CountingBoards::new(Arc::new(CountingState::new()));
    let providers: [&dyn BoardProvider; 3] =
        [&counting, &PARTY_BOARDS, &GamblingBoards];

    let mut boards: Vec<_> = providers
        .into_iter()
        .flat_map(|provider| {
            let group = provider.group().name;
            provider.boards().iter().map(move |board| (group, board))
        })
        .collect();
    boards.push(("test", &CHANNEL_ONLY));
    boards
}

fn pairs(fields: &[(&str, &str)]) -> Vec<(String, String)> {
    fields
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn milestone(stat: &str, threshold: &str, role: &str) -> MilestoneForm {
    MilestoneForm {
        stat: stat.to_owned(),
        threshold: threshold.to_owned(),
        role_id: role.to_owned(),
        sticky: "true".to_owned(),
        ..MilestoneForm::default()
    }
}

fn podium(board: &str, channel: &str, role: &str, announce: &str) -> PodiumForm {
    PodiumForm {
        board: board.to_owned(),
        channel_id: channel.to_owned(),
        places: "3".to_owned(),
        role_id: role.to_owned(),
        announce_channel_id: announce.to_owned(),
        ..PodiumForm::default()
    }
}

fn live(board: &str, scope: &str, ranked: &str, target: &str) -> LiveForm {
    LiveForm {
        board: board.to_owned(),
        scope: scope.to_owned(),
        scope_channel_id: ranked.to_owned(),
        target_channel_id: target.to_owned(),
        ..LiveForm::default()
    }
}

#[test]
fn every_form_reads_its_fields() {
    let form = MilestoneForm::from_pairs(pairs(&[
        ("guild", "7"),
        ("bot", "zayden"),
        ("stat", "counting.counts"),
        ("threshold", "100"),
        ("role_id", "30"),
        ("sticky", "false"),
    ]))
    .unwrap();
    assert_eq!(
        (form.stat.as_str(), form.threshold.as_str(), form.sticky.as_str()),
        ("counting.counts", "100", "false")
    );

    let form = PodiumForm::from_pairs(pairs(&[
        ("guild", "7"),
        ("bot", "zayden"),
        ("board", "party.trivia:week"),
        ("channel_id", ""),
        ("places", "1"),
        ("role_id", "30"),
        ("announce_channel_id", "21"),
    ]))
    .unwrap();
    assert_eq!(form.announce_channel_id, "21");

    let form = LiveForm::from_pairs(pairs(&[
        ("guild", "7"),
        ("bot", "maria"),
        ("board", "party.trivia:all"),
        ("scope", "server"),
        ("scope_channel_id", ""),
        ("target_channel_id", "21"),
    ]))
    .unwrap();
    assert_eq!(
        (form.bot.as_str(), form.target_channel_id.as_str()),
        ("maria", "21")
    );

    let form = ResultsForm::from_pairs(pairs(&[
        ("guild", "7"),
        ("bot", "zayden"),
        ("payout", "gambling.lotto"),
        ("results_channel_id", ""),
    ]))
    .unwrap();
    assert_eq!(form.payout, "gambling.lotto");

    let row = [("guild", "7"), ("bot", "zayden"), ("id", "4")];
    assert_eq!(MilestoneRefForm::from_pairs(pairs(&row)).unwrap().id, "4");
    assert_eq!(PodiumRefForm::from_pairs(pairs(&row)).unwrap().id, "4");
    assert_eq!(PostRefForm::from_pairs(pairs(&row)).unwrap().id, "4");
}

#[test]
fn a_form_refuses_missing_and_unknown_fields() {
    let short = pairs(&[("guild", "7"), ("bot", "zayden")]);
    assert_eq!(
        PostRefForm::from_pairs(short),
        Err(EngagementError::MissingField("id"))
    );

    let extra = pairs(&[("guild", "7"), ("bot", "zayden"), ("id", "4"), ("x", "1")]);
    assert_eq!(
        MilestoneRefForm::from_pairs(extra),
        Err(EngagementError::UnknownField("x".to_owned()))
    );
}

#[test]
fn a_goal_runs_from_one_to_a_trillion() {
    assert_eq!(parse_threshold("1"), Ok(1));
    assert_eq!(parse_threshold(" 250 "), Ok(250));
    assert_eq!(parse_threshold("1000000000000"), Ok(MAX_THRESHOLD));
    for bad in ["0", "-1", "1000000000001", "", "x", "1.5"] {
        assert_eq!(
            parse_threshold(bad),
            Err(EngagementError::RewardThreshold),
            "{bad}"
        );
    }
}

#[test]
fn places_run_from_one_to_twenty_five() {
    assert_eq!(parse_places("1"), Ok(1));
    assert_eq!(parse_places(" 25 "), Ok(25));
    for bad in ["0", "26", "-1", "", "x", "70000"] {
        assert_eq!(parse_places(bad), Err(EngagementError::RewardPlaces), "{bad}");
    }
}

#[test]
fn a_board_value_names_a_board_of_the_catalog_and_one_of_its_periods() {
    let boards = catalog();
    let (board, period) = parse_board("party.trivia:month", &boards).unwrap();
    assert_eq!((board.key, period), ("party.trivia", BoardPeriod::Month));

    for bad in [
        "",
        "party.trivia",
        "party.trivia:",
        ":week",
        "levels.xp:all",
        "nope:week",
        "party.trivia:year",
        "gambling.coins:week",
        "counting.users:week",
        "party.trivia:week:month",
    ] {
        assert_eq!(
            parse_board(bad, &boards),
            Err(EngagementError::RewardBoard),
            "{bad}"
        );
    }
}

#[test]
fn a_milestone_needs_a_stat_of_the_catalog_and_a_role() {
    let parsed =
        parse_milestone(&milestone("counting.counts", "100", "30"), STATS).unwrap();
    assert_eq!(
        (parsed.stat.key, parsed.threshold, parsed.role_id, parsed.sticky),
        ("counting.counts", 100, 30, true)
    );

    for (form, error) in [
        (milestone("", "100", "30"), EngagementError::RewardStat),
        (milestone("levels.level", "100", "30"), EngagementError::RewardStat),
        (milestone("counting.counts", "0", "30"), EngagementError::RewardThreshold),
        (milestone("counting.counts", "1", ""), EngagementError::Invalid("role")),
        (milestone("counting.counts", "1", "0"), EngagementError::Invalid("role")),
        (
            MilestoneForm {
                sticky: "maybe".to_owned(),
                ..milestone("counting.counts", "1", "30")
            },
            EngagementError::Invalid("toggle"),
        ),
    ] {
        assert_eq!(parse_milestone(&form, STATS), Err(error), "{form:?}");
    }
}

#[test]
fn a_week_or_month_needs_a_role_an_announcement_or_both() {
    let boards = catalog();
    for period in ["week", "month"] {
        let board = format!("party.trivia:{period}");
        for (role, announce, wanted) in [
            ("30", "", Ok((Some(30), None))),
            ("", "21", Ok((None, Some(21)))),
            ("30", "21", Ok((Some(30), Some(21)))),
            ("", "", Err(EngagementError::RewardNothing)),
        ] {
            let parsed = parse_podium(&podium(&board, "", role, announce), &boards)
                .map(|parsed| (parsed.role_id, parsed.announce_channel_id));
            assert_eq!(parsed, wanted, "{period} {role} {announce}");
        }
    }
}

#[test]
fn an_all_time_board_takes_a_role_and_no_announcement() {
    let boards = catalog();
    for (role, announce, wanted) in [
        ("30", "", Ok((Some(30), None))),
        ("30", "21", Err(EngagementError::RewardAllTime)),
        ("", "21", Err(EngagementError::RewardAllTime)),
        ("", "", Err(EngagementError::RewardAllTime)),
    ] {
        let form = podium("party.trivia:all", "", role, announce);
        let parsed = parse_podium(&form, &boards)
            .map(|parsed| (parsed.role_id, parsed.announce_channel_id));
        assert_eq!(parsed, wanted, "{role} {announce}");
    }
}

#[test]
fn only_counting_boards_that_rank_members_take_a_channel() {
    let boards = catalog();

    let parsed =
        parse_podium(&podium("counting.users:month", "21", "30", ""), &boards)
            .unwrap();
    assert_eq!(
        (parsed.channel_id, parsed.places, parsed.period),
        (Some(21), 3, BoardPeriod::Month)
    );
    assert_eq!(
        parse_podium(&podium("counting.users:month", "", "30", ""), &boards)
            .map(|parsed| parsed.channel_id),
        Ok(None)
    );

    for (form, error) in [
        (
            podium("party.trivia:week", "21", "30", ""),
            EngagementError::RewardChannelBoard,
        ),
        (podium("counting.high:month", "", "30", ""), EngagementError::RewardBoard),
        (podium("test.channel:week", "", "30", ""), EngagementError::RewardShape),
        (
            podium("party.trivia:week", "x", "30", ""),
            EngagementError::Invalid("channel"),
        ),
    ] {
        assert_eq!(parse_podium(&form, &boards), Err(error), "{form:?}");
    }
}

#[test]
fn a_live_board_shows_the_server_every_server_or_one_channel() {
    let boards = catalog();
    let read = |form: LiveForm| {
        parse_live(&form, &boards)
            .map(|parsed| (parsed.scope, parsed.scope_channel_id, parsed.channel_id))
    };

    assert_eq!(
        read(live("counting.users:all", "server", "", "21")),
        Ok((ScopeKind::Server, None, 21))
    );
    assert_eq!(
        read(live("counting.users:all", "global", "", "21")),
        Ok((ScopeKind::Global, None, 21))
    );
    assert_eq!(
        read(live("counting.users:all", "global", "22", "21")),
        Ok((ScopeKind::Channel, Some(22), 21))
    );

    for (form, error) in [
        (live("party.trivia:all", "global", "", "21"), EngagementError::RewardShape),
        (
            live("party.trivia:all", "channel", "", "21"),
            EngagementError::RewardShape,
        ),
        (live("party.trivia:all", "", "", "21"), EngagementError::RewardShape),
        (
            live("party.trivia:all", "server", "22", "21"),
            EngagementError::RewardChannelBoard,
        ),
        (
            live("party.trivia:all", "server", "", ""),
            EngagementError::RewardTextChannel("target_channel_id"),
        ),
        (
            live("party.trivia:year", "server", "", "21"),
            EngagementError::RewardBoard,
        ),
    ] {
        assert_eq!(read(form.clone()), Err(error), "{form:?}");
    }
}

#[test]
fn a_results_form_names_an_offered_payout_and_may_turn_it_off() {
    let payouts = [Payout {
        label: "Lottery",
        key: "gambling.lotto",
        period: BoardPeriod::Week,
    }];
    let form = |payout: &str, channel: &str| ResultsForm {
        payout: payout.to_owned(),
        results_channel_id: channel.to_owned(),
        ..ResultsForm::default()
    };

    assert_eq!(
        parse_results(&form("gambling.lotto", "21"), &payouts),
        Ok((payouts[0], Some(21)))
    );
    assert_eq!(
        parse_results(&form("gambling.lotto", ""), &payouts),
        Ok((payouts[0], None))
    );
    assert_eq!(
        parse_results(&form("gambling.other", "21"), &payouts),
        Err(EngagementError::Invalid("payout"))
    );
    assert_eq!(
        parse_results(&form("gambling.lotto", "x"), &payouts),
        Err(EngagementError::Invalid("channel"))
    );
}

#[test]
fn reward_action_names_are_the_page_addresses() {
    assert_eq!(reward_actions(), [
        "add-milestone",
        "remove-milestone",
        "add-podium",
        "remove-podium",
        "add-live",
        "remove-live",
        "save-results",
    ]);
}
