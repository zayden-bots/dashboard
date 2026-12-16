use counting::settings::ChannelConfig;
use counting::store::RunRecord;
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::view::{View, ViewExt, component, view};

use crate::components::data_table::{data_cell, data_row, data_table};
use crate::engagement::counting::CountingPage;
use crate::engagement::counting::history::{
    BarKind,
    CHART_H,
    CHART_W,
    chart,
    run_date,
};

const fn kind_class(kind: BarKind) -> &'static str {
    match kind {
        BarKind::Fail => "fill-destructive",
        BarKind::Completed => "fill-primary",
        BarKind::Reset => "fill-muted-foreground",
        BarKind::Live => "fill-primary opacity-60",
    }
}

#[component]
async fn legend_item(cx: &Cx, class: &'static str, text: &str) -> Result<impl View> {
    Ok(view! {
        <li class="flex items-center gap-2">
            <svg viewBox="0 0 10 10" class="w-3 h-3" aria-hidden="true">
                <rect width="10" height="10" class=(class)></rect>
            </svg>
            <span>(text)</span>
        </li>
    })
}

#[component]
async fn run_row(cx: &Cx, run: &RunRecord) -> Result<impl View> {
    let ended = run_date(run.ended_secs);
    let reached = format!("#{}", run.reached);
    let ranked = if run.ranked { "Yes" } else { "No" };

    Ok(view! {
        data_row(
            data_cell(label: "Ended", header: true, (ended.as_str()))
            data_cell(label: "Reached", numeric: true, (reached.as_str()))
            data_cell(label: "How it ended", (run.end.label()))
            data_cell(label: "Ranked", (ranked))
        )
    })
}

#[component]
pub(super) async fn history(
    cx: &Cx,
    page: &CountingPage,
    config: &ChannelConfig,
) -> Result<impl View> {
    let runs = &page.extras_for(config.channel_id).runs;
    let row = page.rows.iter().find(|row| row.channel_id == config.channel_id);
    let best = row.map_or(0, |row| row.state.best);
    let live = row.map(|row| row.state.idx);
    let drawn = chart(runs, live, best);
    let last = runs.last().map_or(0, |run| run.reached);
    let summary = format!(
        "Last {} runs; best #{best}; most recent ended at #{last}",
        runs.len()
    );
    let max_label = drawn.max.to_string();
    let view_box = format!("0 0 {CHART_W} {}", CHART_H + 16);
    let axis_y = CHART_H + 14;
    let width = CHART_W;

    Ok(view! {
        <h3 class="label">"Run history"</h3>
        if drawn.bars.is_empty() {
            <p class="page-lead">"No finished runs yet."</p>
        } else {
            <svg
                viewBox=(view_box.as_str())
                role="img"
                aria-label=(summary.as_str())
                class="w-full h-auto"
            >
                #[key(i)]
                for (i, bar) in drawn.bars.iter().enumerate() {
                    <rect
                        x=(bar.x)
                        y=(bar.y)
                        width=(bar.w)
                        height=(bar.h)
                        class=(kind_class(bar.kind))
                    >
                        <title>(bar.title.as_str())</title>
                    </rect>
                }
                if let Some(y) = drawn.best_y {
                    <line
                        x1="0"
                        x2=(width)
                        y1=(y)
                        y2=(y)
                        class="stroke-muted-foreground"
                        stroke-dasharray="4 4"
                    ></line>
                }
                <text x="0" y=(axis_y) class="fill-muted-foreground text-xs">"0"</text>
                <text
                    x=(width)
                    y=(axis_y)
                    text-anchor="end"
                    class="fill-muted-foreground text-xs"
                >
                    (max_label.as_str())
                </text>
            </svg>
            <ul class="flex flex-wrap gap-4 text-sm">
                legend_item(class: "fill-destructive", text: "Ruined")
                legend_item(class: "fill-primary", text: "Completed")
                legend_item(class: "fill-muted-foreground", text: "Reset by an admin")
                legend_item(class: "fill-primary opacity-60", text: "Current run")
                <li class="flex items-center gap-2">
                    <svg viewBox="0 0 10 10" class="w-3 h-3" aria-hidden="true">
                        <line
                            x1="0"
                            x2="10"
                            y1="5"
                            y2="5"
                            class="stroke-muted-foreground"
                            stroke-dasharray="2 2"
                        ></line>
                    </svg>
                    <span>"Best"</span>
                </li>
            </ul>
            <details>
                <summary>"Recent runs as a table"</summary>
                data_table(
                    caption: "Recent runs",
                    columns: &["Ended", "Reached", "How it ended", "Ranked"],
                    #[key(run.id)]
                    for run in runs.iter().rev().take(10) {
                        run_row(run: run)
                    }
                )
            </details>
        }
    }
    .boxed())
}
