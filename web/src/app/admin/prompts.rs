use std::fmt::Write as _;
use std::str::FromStr;

use party::Rating;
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

use super::PROMPTS_TITLE;
use super::gate::{Gate, closed, gate};
use crate::admin::AdminError;
use crate::admin::party::{
    PromptQueue,
    QUEUE_PAGE_SIZE,
    promote_prompt,
    prompt_queue,
    reject_prompt,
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
use crate::components::tabs::{tabs_list, tabs_trigger};
use crate::flash::{Flash, FlashKind, set as set_flash, take as take_flash};
use crate::form::fold;
use crate::shell::app_shell;

path_param!(action);

const PATH: &str = "/admin/prompts";
const TIME_FORMAT: &str = "%Y-%m-%d %H:%M UTC";
const REJECT_PROMPT: &str =
    "The prompt stays in its server but won't join the shared deck.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Decision {
    Promote,
    Reject,
}

impl Decision {
    fn find(name: &str) -> Option<Self> {
        match name {
            "promote" => Some(Self::Promote),
            "reject" => Some(Self::Reject),
            _ => None,
        }
    }

    const fn done(self) -> &'static str {
        match self {
            Self::Promote => "Promoted to the shared deck.",
            Self::Reject => "Rejected.",
        }
    }
}

fn queue_href(rating: Option<Rating>, page: i64) -> String {
    let mut href = PATH.to_owned();
    let mut separator = '?';
    if let Some(rating) = rating {
        let _ = write!(href, "{separator}rating={}", rating.as_str());
        separator = '&';
    }
    if page > 1 {
        let _ = write!(href, "{separator}page={page}");
    }
    href
}

fn request_view(cx: &Cx) -> (Option<Rating>, i64) {
    let (mut rating, mut page) = (None, None);

    for (key, value) in
        form_urlencoded::parse(uri(cx).query().unwrap_or_default().as_bytes())
    {
        match key.as_ref() {
            "rating" if rating.is_none() => rating = Some(value),
            "page" if page.is_none() => page = Some(value),
            _ => {},
        }
    }

    (
        rating.and_then(|raw| Rating::from_str(&raw).ok()),
        page.and_then(|raw| raw.trim().parse::<i64>().ok())
            .filter(|page| *page >= 1)
            .unwrap_or(1),
    )
}

#[page(with(Metadata::new().title(PROMPTS_TITLE)))]
pub(crate) async fn prompts(cx: &Cx) -> Result<impl View> {
    let access = gate(cx, WebRole::Operator).await?;
    if access != Gate::Open {
        return Ok(view! { closed(role: WebRole::Operator, gate: access) }.boxed());
    }
    let (rating, page) = request_view(cx);
    let notice = take_flash(cx);

    Ok(view! {
        app_shell(
            prompt_review_page(rating: rating, page: page, notice: notice.as_ref())
        )
    }
    .boxed())
}

#[page(POST "./{action}")]
pub(super) async fn decide(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let access = gate(cx, WebRole::Operator).await?;
    if access != Gate::Open {
        return Ok(view! { closed(role: WebRole::Operator, gate: access) }.boxed());
    }
    let Some(decision) = Decision::find(action(cx)) else {
        return Err(not_found().into());
    };

    let rating = match apply(cx, decision, pairs).await {
        Ok(rating) => rating,
        Err(error) => {
            let failure = error.to_string();

            return Ok(view! {
                (StatusCode::UNPROCESSABLE_ENTITY)
                app_shell(
                    prompt_review_page(
                        rating: None,
                        page: 1,
                        failure: Some(failure.as_str())
                    )
                )
            }
            .boxed());
        },
    };

    set_flash(cx, FlashKind::Success, decision.done())?;
    Err(see_other(queue_href(rating, 1)).into())
}

async fn apply(
    cx: &Cx,
    decision: Decision,
    pairs: Vec<(String, String)>,
) -> std::result::Result<Option<Rating>, AdminError> {
    let [id, rating, revision] = fold(pairs, ["id", "rating", "revision"])
        .map_err(|e| AdminError::Party(e.to_string()))?;
    let id = id
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| AdminError::Party("invalid prompt id".to_owned()))?;
    let rating = Rating::from_str(rating.trim()).ok();
    let revision = revision.trim();
    if revision.len() != 64
        || !revision.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(AdminError::Party("invalid revision".to_owned()));
    }

    match decision {
        Decision::Promote => promote_prompt(cx, id, revision).await?,
        Decision::Reject => reject_prompt(cx, id, revision).await?,
    }

    Ok(rating)
}

#[component]
async fn prompt_review_page(
    cx: &Cx,
    rating: Option<Rating>,
    page: i64,
    #[default] notice: Option<&Flash>,
    #[default] failure: Option<&str>,
) -> Result<impl View> {
    let queue = prompt_queue(cx, rating, page).await;

    Ok(view! {
        <div class="page">
            <div class="page-header">
                <div>
                    <h1>"Prompt review"</h1>
                    <p class="page-lead">
                        "Prompts that servers added or edited, waiting to join the shared deck."
                    </p>
                </div>
            </div>
            flash(notice: notice)
            if let Some(message) = failure {
                alert(
                    variant: AlertVariant::Destructive,
                    attrs: attributes! {
                        class="error"
                        id="review-summary"
                        role="alert"
                        tabindex="-1"
                        autofocus=""
                    },
                    alert_title((format!("Not changed: {message}")))
                )
            }
            rating_tabs(rating: rating)
            match queue {
                Err(error) => alert(
                    variant: AlertVariant::Destructive,
                    attrs: attributes! { class="error" },
                    alert_title(
                        "Couldn't load the queue: "
                        (error.to_string())
                    )
                ),
                Ok(queue) => queue_body(queue: &queue),
            }
        </div>
    }
    .boxed())
}

#[component]
async fn rating_tabs(cx: &Cx, rating: Option<Rating>) -> Result<impl View> {
    Ok(view! {
        <nav aria-label="Rating">
            tabs_list(
                tabs_trigger(
                    active: rating.is_none(),
                    attrs: link_attrs(cx, queue_href(None, 1), PrefetchMode::Intent),
                    "All"
                )
                tabs_trigger(
                    active: rating == Some(Rating::Teen),
                    attrs: link_attrs(
                        cx,
                        queue_href(Some(Rating::Teen), 1),
                        PrefetchMode::Intent,
                    ),
                    "Teen (Zayden)"
                )
                tabs_trigger(
                    active: rating == Some(Rating::Adult),
                    attrs: link_attrs(
                        cx,
                        queue_href(Some(Rating::Adult), 1),
                        PrefetchMode::Intent,
                    ),
                    "Adult (Maria)"
                )
            )
        </nav>
    })
}

#[component]
async fn queue_body(cx: &Cx, queue: &PromptQueue) -> Result<impl View> {
    let has_next = queue.page.saturating_mul(QUEUE_PAGE_SIZE) < queue.total;
    let filter = queue.rating.map_or("", Rating::as_str);

    Ok(view! {
        if queue.items.is_empty() {
            <p class="text-text-2">"Nothing waiting for review."</p>
        } else {
            table(
                table_header(
                    table_row(
                        table_head("Kind")
                        table_head("Rating")
                        table_head("Prompt")
                        table_head("Server")
                        table_head("Submitted")
                        table_head("Actions")
                    )
                )
                table_body(
                    #[key(item.prompt.id)]
                    for item in &queue.items {
                        table_row(
                            table_cell((item.prompt.kind.as_str()))
                            table_cell((item.prompt.rating.as_str()))
                            table_cell(
                                <p class="m-0">(item.prompt.body.as_str())</p>
                                match &item.prompt.trivia {
                                    Some(party::Trivia::Choice { choices, answer }) => <ol class="m-0 pl-5">
                                        #[key(index)]
                                        for (index, choice) in choices.iter().enumerate() {
                                            <li>
                                                (choice.as_str())
                                                if index == *answer {
                                                    " ✓"
                                                }
                                            </li>
                                        }
                                    </ol>,
                                    Some(party::Trivia::Open { accepted }) => <p class="m-0">
                                        (format!("Open-ended \u{b7} accepts: {}", accepted.join(" / ")))
                                    </p>,
                                    None => "",
                                }
                                if let Some(replaced) = item.replaces_id {
                                    <p class="field-hint">
                                        (format!("Edits shared prompt #{replaced}"))
                                    </p>
                                }
                            )
                            table_cell(
                                <a href=(format!("/guild/{}", item.guild_id))>
                                    <span class="mono">(item.guild_id)</span>
                                </a>
                            )
                            table_cell(
                                (item.created_at.strftime(TIME_FORMAT).to_string())
                            )
                            table_cell(
                                <div class="flex flex-wrap items-center gap-2">
                                    <form
                                        method="post"
                                        action=(format!("{PATH}/promote"))
                                        data-pending=""
                                    >
                                        <input
                                            type="hidden"
                                            name="id"
                                            value=(item.prompt.id.to_string())
                                        >
                                        <input type="hidden" name="rating" value=(filter)>
                                        <input
                                            type="hidden"
                                            name="revision"
                                            value=(item.revision.as_str())
                                        >
                                        <button
                                            type="submit"
                                            class=(button_variants(
                                                ButtonVariant::Primary,
                                                ButtonSize::Md,
                                            ))
                                        >
                                            "Promote"
                                        </button>
                                    </form>
                                    <form
                                        method="post"
                                        action=(format!("{PATH}/reject"))
                                        data-pending=""
                                    >
                                        <input
                                            type="hidden"
                                            name="id"
                                            value=(item.prompt.id.to_string())
                                        >
                                        <input type="hidden" name="rating" value=(filter)>
                                        <input
                                            type="hidden"
                                            name="revision"
                                            value=(item.revision.as_str())
                                        >
                                        confirm_button(
                                            label: "Reject",
                                            prompt: REJECT_PROMPT,
                                            confirm: "Reject"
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
            queue_pager(rating: queue.rating, page: queue.page, has_next: has_next)
        }
    }
    .boxed())
}

#[component]
async fn queue_pager(
    cx: &Cx,
    rating: Option<Rating>,
    page: i64,
    has_next: bool,
) -> Result<impl View> {
    let previous = (page > 1).then(|| queue_href(rating, page - 1));
    let next = has_next.then(|| queue_href(rating, page.saturating_add(1)));
    let here = queue_href(rating, page);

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
