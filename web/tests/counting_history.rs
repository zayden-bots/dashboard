use counting::store::{RunEnd, RunRecord};
use web::engagement::counting::history::{
    BarKind,
    CHART_H,
    CHART_W,
    chart,
    run_date,
};

const fn run(reached: i64, end: RunEnd, ranked: bool) -> RunRecord {
    RunRecord {
        id: 1,
        reached,
        ended_secs: 1_700_000_000,
        end,
        ruined_by: None,
        ranked,
    }
}

#[test]
fn no_runs_and_no_live_run_draw_nothing() {
    let drawn = chart(&[], None, 40);
    assert_eq!(drawn.bars.len(), 0);
    assert_eq!(drawn.max, 0);
    assert_eq!(drawn.best_y, None);
    assert_eq!(chart(&[], Some(0), 0).bars.len(), 0);
}

#[test]
fn a_single_run_fills_the_full_height() {
    let drawn = chart(&[run(50, RunEnd::WrongNumber, true)], None, 0);
    let bar = &drawn.bars[0];
    assert_eq!((bar.x, bar.y, bar.h), (0, 0, CHART_H));
    assert_eq!(bar.w, CHART_W - 2);
    assert_eq!(drawn.max, 50);
    assert_eq!(drawn.best_y, None);
}

#[test]
fn heights_are_proportional_with_a_minimum_of_one() {
    let runs = [
        run(100, RunEnd::WrongNumber, true),
        run(50, RunEnd::DoubleCount, true),
        run(0, RunEnd::WrongNumber, true),
    ];
    let drawn = chart(&runs, None, 0);
    let heights: Vec<i64> = drawn.bars.iter().map(|bar| bar.h).collect();
    assert_eq!(heights, [CHART_H, CHART_H / 2, 1]);
    assert_eq!(drawn.bars[2].y, CHART_H - 1);
}

#[test]
fn the_live_run_is_last_and_kinds_follow_how_runs_ended() {
    let runs = [
        run(10, RunEnd::WrongNumber, true),
        run(20, RunEnd::DoubleCount, true),
        run(30, RunEnd::Completed, true),
        run(40, RunEnd::AdminReset, true),
        run(50, RunEnd::Migrated, true),
    ];
    let drawn = chart(&runs, Some(7), 0);
    let kinds: Vec<BarKind> = drawn.bars.iter().map(|bar| bar.kind).collect();
    assert_eq!(kinds, [
        BarKind::Fail,
        BarKind::Fail,
        BarKind::Completed,
        BarKind::Reset,
        BarKind::Reset,
        BarKind::Live,
    ]);
    let live = &drawn.bars[5];
    assert_eq!(live.value, 7);
    assert_eq!(live.title, "Current run: #7");
}

#[test]
fn the_best_line_sits_at_its_height_and_can_raise_the_scale() {
    let drawn = chart(&[run(50, RunEnd::WrongNumber, true)], None, 100);
    assert_eq!(drawn.max, 100);
    assert_eq!(drawn.best_y, Some(0));
    assert_eq!(drawn.bars[0].h, CHART_H / 2);

    let drawn = chart(&[run(100, RunEnd::WrongNumber, true)], None, 25);
    assert_eq!(drawn.best_y, Some(CHART_H - CHART_H / 4));
}

#[test]
fn huge_values_do_not_overflow() {
    let big = i64::MAX / 2;
    let runs =
        [run(big, RunEnd::WrongNumber, true), run(big / 2, RunEnd::Completed, true)];
    let drawn = chart(&runs, Some(i64::MAX), i64::MAX);
    assert_eq!(drawn.max, i64::MAX);
    assert!(drawn.bars.iter().all(|bar| bar.h >= 1 && bar.y + bar.h == CHART_H));
    assert_eq!(drawn.best_y, Some(0));
}

#[test]
fn a_hundred_runs_get_narrow_slots() {
    let runs: Vec<RunRecord> =
        (1..=100).map(|n| run(n, RunEnd::WrongNumber, true)).collect();
    let drawn = chart(&runs, None, 0);
    assert_eq!(drawn.bars[1].x, 6);
    assert_eq!(drawn.bars[0].w, 4);
}

#[test]
fn titles_name_the_date_the_result_and_unranked_runs() {
    let drawn = chart(
        &[run(42, RunEnd::WrongNumber, true), run(9, RunEnd::AdminReset, false)],
        None,
        0,
    );
    assert_eq!(
        drawn.bars[0].title,
        "Run ended 2023-11-14: reached #42 (Wrong number)"
    );
    assert_eq!(
        drawn.bars[1].title,
        "Run ended 2023-11-14: reached #9 (Reset by an admin) — not ranked"
    );
    assert_eq!(run_date(0), "1970-01-01");
}
