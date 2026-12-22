use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::{not_found, see_other};
use topcoat::router::request::uri;
use topcoat::router::{StatusCode, page, path_param};
use topcoat::runtime::{PrefetchMode, link_attrs};
use topcoat::view::{View, ViewExt, attributes, component, view};
use url::form_urlencoded;

use super::GIFS_TITLE;
use super::gate::{Gate, closed, gate};
use crate::admin::AdminError;
use crate::admin::party::{
    GifQueue,
    QUEUE_PAGE_SIZE,
    confirm_gif,
    gif_queue,
    unblock_gif,
};
use crate::auth::WebRole;
use crate::components::alert::{AlertVariant, alert, alert_title};
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::confirm::confirm_button;
use crate::components::flash::flash;
use crate::components::pagination::{
    pagination,
    pagination_content,
    pagination_item,
    pagination_link,
    pagination_next,
    pagination_previous,
};
use crate::components::table::{
    table,
    table_body,
    table_cell,
    table_head,
    table_header,
    table_row,
};
use crate::flash::{Flash, FlashKind, set as set_flash, take as take_flash};
use crate::form::fold;
use crate::shell::app_shell;

path_param!(action);

const PATH: &str = "/admin/gifs";
const TIME_FORMAT: &str = "%Y-%m-%d %H:%M UTC";
const MAX_URL_CHARS: usize = 2048;
const UNBLOCK_PROMPT: &str = "The GIF can be shown by /fun emote again.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Keep,
    Unblock,
}

impl Verdict {
    fn find(name: &str) -> Option<Self> {
        match name {
            "confirm" => Some(Self::Keep),
            "unblock" => Some(Self::Unblock),
            _ => None,
        }
    }

    const fn done(self) -> &'static str {
        match self {
            Self::Keep => "Kept on the blocklist.",
            Self::Unblock => "Unblocked.",
        }
    }
}

fn queue_href(page: i64) -> String {
    if page > 1 { format!("{PATH}?page={page}") } else { PATH.to_owned() }
}

fn request_page(cx: &Cx) -> i64 {
    form_urlencoded::parse(uri(cx).query().unwrap_or_default().as_bytes())
        .find(|(key, _)| key == "page")
        .and_then(|(_, value)| value.trim().parse::<i64>().ok())
        .filter(|page| *page >= 1)
        .unwrap_or(1)
}

#[page(with(Metadata::new().title(GIFS_TITLE)))]
pub(crate) async fn gifs(cx: &Cx) -> Result<impl View> {
    let access = gate(cx, WebRole::Operator).await?;
    if access != Gate::Open {
        return Ok(view! { closed(role: WebRole::Operator, gate: access) }.boxed());
    }
    let page = request_page(cx);
    let notice = take_flash(cx);

    Ok(view! { app_shell(gif_report_page(page: page, notice: notice.as_ref())) }
        .boxed())
}

#[page(POST "./{action}")]
pub(super) async fn rule(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let access = gate(cx, WebRole::Operator).await?;
    if access != Gate::Open {
        return Ok(view! { closed(role: WebRole::Operator, gate: access) }.boxed());
    }
    let Some(verdict) = Verdict::find(action(cx)) else {
        return Err(not_found().into());
    };

    if let Err(error) = apply(cx, verdict, pairs).await {
        let failure = error.to_string();

        return Ok(view! {
            (StatusCode::UNPROCESSABLE_ENTITY)
            app_shell(gif_report_page(page: 1, failure: Some(failure.as_str())))
        }
        .boxed());
    }

    set_flash(cx, FlashKind::Success, verdict.done())?;
    Err(see_other(PATH).into())
}

async fn apply(
    cx: &Cx,
    verdict: Verdict,
    pairs: Vec<(String, String)>,
) -> std::result::Result<(), AdminError> {
    let [url] =
        fold(pairs, ["url"]).map_err(|e| AdminError::Party(e.to_string()))?;
    let url = url.trim();
    if url.is_empty() || url.chars().count() > MAX_URL_CHARS {
        return Err(AdminError::Party("invalid url".to_owned()));
    }

    match verdict {
        Verdict::Keep => confirm_gif(cx, url).await,
        Verdict::Unblock => unblock_gif(cx, url).await,
    }
}

#[component]
async fn gif_report_page(
    cx: &Cx,
    page: i64,
    #[default] notice: Option<&Flash>,
    #[default] failure: Option<&str>,
) -> Result<impl View> {
    let queue = gif_queue(cx, page).await;

    Ok(view! {
        <div class="page">
            <div class="page-header">
                <div>
                    <h1>"GIF reports"</h1>
                    <p class="page-lead">
                        "GIFs members reported from /fun emote. They are blocked right away; keep them blocked or unblock them."
                    </p>
                </div>
            </div>
            flash(notice: notice)
            if let Some(message) = failure {
                alert(
                    variant: AlertVariant::Destructive,
                    attrs: attributes! {
                        class="error"
                        id="gif-summary"
                        role="alert"
                        tabindex="-1"
                        autofocus=""
                    },
                    alert_title((format!("Not changed: {message}")))
                )
            }
            match queue {
                Err(error) => alert(
                    variant: AlertVariant::Destructive,
                    attrs: attributes! { class="error" },
                    alert_title(
                        "Couldn't load the reports: "
                        (error.to_string())
                    )
                ),
                Ok(queue) => report_body(queue: &queue),
            }
        </div>
    }
    .boxed())
}

#[component]
async fn report_body(cx: &Cx, queue: &GifQueue) -> Result<impl View> {
    let has_next = queue.page.saturating_mul(QUEUE_PAGE_SIZE) < queue.total;

    Ok(view! {
        if queue.items.is_empty() {
            <p class="text-text-2">"No GIF reports waiting."</p>
        } else {
            table(
                table_header(
                    table_row(
                        table_head("Preview")
                        table_head("Rating")
                        table_head("Reason")
                        table_head("Reporter")
                        table_head("Server")
                        table_head("Reported")
                        table_head("Actions")
                    )
                )
                table_body(
                    #[key(report.url.as_str())]
                    for report in &queue.items {
                        table_row(
                            table_cell(
                                if report.url.starts_with("https://") {
                                    <img
                                        src=(report.url.as_str())
                                        alt="Reported GIF"
                                        loading="lazy"
                                        referrerpolicy="no-referrer"
                                        class="max-h-[160px] max-w-[220px] rounded-control object-contain"
                                    >
                                    <a
                                        href=(report.url.as_str())
                                        rel="noopener noreferrer"
                                        target="_blank"
                                    >
                                        "Open"
                                    </a>
                                }
                                <p class="mono truncate m-0">(report.url.as_str())</p>
                            )
                            table_cell((report.rating.as_str()))
                            table_cell(
                                if let Some(reason) = &report.reason {
                                    (reason.as_str())
                                } else {
                                    "—"
                                }
                            )
                            table_cell(
                                if let Some(user) = report.reported_by {
                                    <span class="mono">(user)</span>
                                } else {
                                    "—"
                                }
                            )
                            table_cell(
                                if let Some(guild) = report.guild_id {
                                    <a href=(format!("/guild/{guild}"))>
                                        <span class="mono">(guild)</span>
                                    </a>
                                } else {
                                    "—"
                                }
                            )
                            table_cell((report.at.strftime(TIME_FORMAT).to_string()))
                            table_cell(
                                <div class="flex flex-wrap items-center gap-2">
                                    <form
                                        method="post"
                                        action=(format!("{PATH}/confirm"))
                                        data-pending=""
                                    >
                                        <input
                                            type="hidden"
                                            name="url"
                                            value=(report.url.as_str())
                                        >
                                        <button
                                            type="submit"
                                            class=(button_variants(
                                                ButtonVariant::Primary,
                                                ButtonSize::Md,
                                            ))
                                        >
                                            "Keep blocked"
                                        </button>
                                    </form>
                                    <form
                                        method="post"
                                        action=(format!("{PATH}/unblock"))
                                        data-pending=""
                                    >
                                        <input
                                            type="hidden"
                                            name="url"
                                            value=(report.url.as_str())
                                        >
                                        confirm_button(
                                            label: "Unblock",
                                            prompt: UNBLOCK_PROMPT,
                                            confirm: "Unblock"
                                        )
                                    </form>
                                </div>
                            )
                        )
                    }
                )
            )
        }
        if queue.page > 1 || has_next {
            report_pager(page: queue.page, has_next: has_next)
        }
    }
    .boxed())
}

#[component]
async fn report_pager(cx: &Cx, page: i64, has_next: bool) -> Result<impl View> {
    let previous = (page > 1).then(|| queue_href(page - 1));
    let next = has_next.then(|| queue_href(page.saturating_add(1)));
    let here = queue_href(page);

    Ok(view! {
        pagination(
            attrs: attributes! { class="mt-5" },
            pagination_content(
                if let Some(href) = previous {
                    pagination_item(
                        pagination_previous(
                            attrs: link_attrs(cx, href, PrefetchMode::Intent)
                        )
                    )
                }
                pagination_item(
                    pagination_link(
                        active: true,
                        attrs: link_attrs(cx, here, PrefetchMode::Intent),
                        (page)
                    )
                )
                if let Some(href) = next {
                    pagination_item(
                        pagination_next(
                            attrs: link_attrs(cx, href, PrefetchMode::Intent)
                        )
                    )
                }
            )
        )
    })
}
