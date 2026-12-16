use counting::store::{RunEnd, RunRecord};

pub const CHART_W: i64 = 600;
pub const CHART_H: i64 = 160;
pub const GAP: i64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarKind {
    Fail,
    Completed,
    Reset,
    Live,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bar {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
    pub kind: BarKind,
    pub value: i64,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chart {
    pub bars: Vec<Bar>,
    pub max: i64,
    pub best_y: Option<i64>,
}

#[must_use]
pub fn run_date(ended_secs: i64) -> String {
    jiff::Timestamp::from_second(ended_secs).map_or_else(
        |_error| "an unknown date".to_owned(),
        |at| at.strftime("%Y-%m-%d").to_string(),
    )
}

const fn kind_of(end: RunEnd) -> BarKind {
    match end {
        RunEnd::WrongNumber | RunEnd::DoubleCount => BarKind::Fail,
        RunEnd::Completed => BarKind::Completed,
        RunEnd::AdminReset | RunEnd::Migrated => BarKind::Reset,
    }
}

fn scaled(value: i64, max: i64) -> i64 {
    let scaled = i128::from(value.max(0)) * i128::from(CHART_H) / i128::from(max);
    i64::try_from(scaled).unwrap_or(CHART_H)
}

#[must_use]
pub fn chart(runs: &[RunRecord], live: Option<i64>, best: i64) -> Chart {
    let live = live.filter(|idx| *idx > 0);
    let points: Vec<(i64, BarKind, String)> = runs
        .iter()
        .map(|run| {
            let mut title = format!(
                "Run ended {}: reached #{} ({})",
                run_date(run.ended_secs),
                run.reached,
                run.end.label()
            );
            if !run.ranked {
                title.push_str(" — not ranked");
            }
            (run.reached, kind_of(run.end), title)
        })
        .chain(live.map(|idx| (idx, BarKind::Live, format!("Current run: #{idx}"))))
        .collect();

    if points.is_empty() {
        return Chart { bars: Vec::new(), max: 0, best_y: None };
    }

    let max = points.iter().map(|(value, ..)| *value).fold(best.max(1), i64::max);
    let count = i64::try_from(points.len()).unwrap_or(i64::MAX);
    let slot = (CHART_W / count).max(1);
    let width = (slot - GAP).max(1);

    let bars = points
        .into_iter()
        .zip(0..)
        .map(|((value, kind, title), index)| {
            let h = scaled(value, max).max(1);
            Bar { x: index * slot, y: CHART_H - h, w: width, h, kind, value, title }
        })
        .collect();

    Chart { bars, max, best_y: (best > 0).then(|| CHART_H - scaled(best, max)) }
}
