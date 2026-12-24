use contracts::profile::{Badge, Progress};
use contracts::{PrivacyGroup, Section, SectionInfo};
use profile::card::ink;
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::error::see_other;
use topcoat::router::{page, query_params};
use topcoat::view::{View, ViewExt, attributes, component, view};
use tracing::warn;
use zayden_core::FormatNum as _;

use super::ACCOUNT_PRIVACY_TITLE;
use super::page::{PAGE as ACCOUNT_PATH, SIGN_IN_PATH};
use crate::app::public::layout::public_layout;
use crate::auth::{
    AuthError,
    app_state,
    remember_login_next,
    require_user,
    user_guilds,
};
use crate::components::alert::{AlertVariant, alert, alert_title};
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::field_row::{field_id, select_row};
use crate::components::flash::flash;
use crate::components::pickers::SelectOption;
use crate::components::progress::progress;
use crate::components::save_bar::save_bar;
use crate::components::switch::switch;
use crate::flash::{Flash, FlashKind, set as set_flash, take as take_flash};
use crate::privacy::{Choice, Server, load_choices, preview, save_choices, servers};
use crate::state::SessionIdentity;

const PAGE: &str = "/account/privacy";
const FORM: &str = "privacy";
const PREVIEW_FORM: &str = "privacy-preview";

#[query_params(error = bad_request)]
struct PrivacyQuery {
    server: Option<String>,
}

const GROUPS: [(PrivacyGroup, &str); 4] = [
    (PrivacyGroup::Profile, "Your profile card"),
    (PrivacyGroup::Leaderboards, "Leaderboards"),
    (PrivacyGroup::Messages, "Messages"),
    (PrivacyGroup::Other, "Watch history"),
];

/// The "What others see" part of the page.
enum Others {
    Unavailable,
    Listed { servers: Vec<Server>, shown: Shown },
}

enum Shown {
    Nothing,
    NotYours,
    Failed(i64),
    Profile(i64, Vec<(&'static SectionInfo, Section)>),
}

impl Others {
    const fn server(&self) -> Option<i64> {
        match self {
            Self::Listed {
                shown: Shown::Failed(id) | Shown::Profile(id, _),
                ..
            } => Some(*id),
            Self::Listed { shown: Shown::Nothing | Shown::NotYours, .. }
            | Self::Unavailable => None,
        }
    }
}

fn page_href(server: Option<i64>) -> String {
    server.map_or_else(|| PAGE.to_owned(), |id| format!("{PAGE}?server={id}"))
}

fn asked_server(cx: &Cx) -> Option<&str> {
    let query = query_params::<PrivacyQuery>(cx).ok()?;
    query.server.as_deref().filter(|value| !value.is_empty())
}

/// Remembers this address and goes to sign in.
fn to_sign_in(cx: &Cx) -> topcoat::Error {
    let server = asked_server(cx).and_then(|raw| raw.parse().ok());
    remember_login_next(cx, &page_href(server))
        .map_or_else(Into::into, |()| see_other(SIGN_IN_PATH).into())
}

async fn signed_in(cx: &Cx) -> Result<SessionIdentity> {
    match require_user(cx).await {
        Ok(identity) => Ok(identity),
        Err(AuthError::Unauthenticated) => Err(to_sign_in(cx)),
        Err(error) => Err(error.into()),
    }
}

async fn own_servers(cx: &Cx, identity: &SessionIdentity) -> Option<Vec<Server>> {
    let found = async {
        let guilds = user_guilds(cx, identity).await?;
        servers(app_state(cx)?, &guilds).await
    };
    match found.await {
        Ok(found) => Some(found),
        Err(error) => {
            warn!(%error, "failed to list the member's servers");
            None
        },
    }
}

/// The server asked for, when it is one of `own`.
fn picked(own: &[Server], asked: &str) -> Option<i64> {
    let id = asked.parse().ok()?;
    own.iter().any(|server| server.id == id).then_some(id)
}

async fn load_others(cx: &Cx, identity: &SessionIdentity) -> Others {
    let Some(servers) = own_servers(cx, identity).await else {
        return Others::Unavailable;
    };
    let Some(asked) = asked_server(cx) else {
        return Others::Listed { servers, shown: Shown::Nothing };
    };
    let Some(id) = picked(&servers, asked) else {
        return Others::Listed { servers, shown: Shown::NotYours };
    };

    let loaded = async { preview(app_state(cx)?, id, identity.user_id).await };
    let shown = match loaded.await {
        Ok(sections) => Shown::Profile(id, sections),
        Err(error) => {
            warn!(%error, guild_id = id, "failed to load the public profile");
            Shown::Failed(id)
        },
    };
    Others::Listed { servers, shown }
}

async fn own_choices(cx: &Cx, user: i64) -> Option<Vec<Choice>> {
    let loaded = async { load_choices(app_state(cx)?, user).await };
    match loaded.await {
        Ok(choices) => Some(choices),
        Err(error) => {
            warn!(%error, "failed to load privacy choices");
            None
        },
    }
}

#[page(with(Metadata::new().title(ACCOUNT_PRIVACY_TITLE)))]
pub(super) async fn account_privacy(cx: &Cx) -> Result<impl View> {
    let notice = take_flash(cx);
    let (choices, others) = match require_user(cx).await {
        Ok(identity) => (
            own_choices(cx, identity.user_id).await,
            load_others(cx, &identity).await,
        ),
        Err(AuthError::Unauthenticated) => return Err(to_sign_in(cx)),
        Err(error) => {
            warn!(%error, "failed to resolve the signed-in user");
            (None, Others::Unavailable)
        },
    };

    Ok(view! {
        public_layout(
            privacy_body(
                notice: notice.as_ref(),
                choices: choices.as_deref(),
                others: &others
            )
        )
    })
}

#[page(POST)]
pub(super) async fn save_account_privacy(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let identity = signed_in(cx).await?;

    match save_choices(app_state(cx)?, identity.user_id, &pairs).await {
        Ok(()) => set_flash(cx, FlashKind::Success, "Privacy settings saved.")?,
        Err(error) => {
            warn!(%error, "failed to save privacy choices");
            set_flash(
                cx,
                FlashKind::Error,
                "Couldn't save your privacy settings. Please try again.",
            )?;
        },
    }

    let server = match asked_server(cx) {
        Some(asked) => {
            own_servers(cx, &identity).await.and_then(|own| picked(&own, asked))
        },
        None => None,
    };
    Err::<(), _>(see_other(page_href(server)).into())
}

#[component]
async fn privacy_body(
    cx: &Cx,
    notice: Option<&Flash>,
    choices: Option<&[Choice]>,
    others: &Others,
) -> Result<impl View> {
    let action = page_href(others.server());

    Ok(view! {
        <div class="page w-full mx-auto my-0 py-16 px-6">
            <div class="page-header">
                <div>
                    <h1>"Privacy"</h1>
                    <p class="page-lead">
                        "These apply in every server. What is off stays private."
                    </p>
                </div>
            </div>
            <p class="mt-0 mb-6">
                <a href=(ACCOUNT_PATH)>"Back to linked accounts"</a>
            </p>
            flash(notice: notice)
            match choices {
                None => {
                    alert(
                        variant: AlertVariant::Destructive,
                        attrs: attributes! { class="error" role="alert" },
                        alert_title(
                            "Your privacy settings couldn't be loaded. Please try again shortly."
                        )
                    )
                }
                Some(choices) => {
                    choices_form(choices: choices, action: &action)
                }
            }
            others_section(others: others)
        </div>
    }
    .boxed())
}

#[component]
async fn choices_form(
    cx: &Cx,
    choices: &[Choice],
    action: &str,
) -> Result<impl View> {
    Ok(view! {
        <form method="post" action=(action) data-pending="" data-dirty-guard="">
            #[key(title)]
            for (group, title) in GROUPS {
                let members: Vec<Choice> = choices
                    .iter()
                    .copied()
                    .filter(|choice| choice.feature.group == group)
                    .collect();
                if !members.is_empty() {
                    <fieldset class="settings-section">
                        <legend>(title)</legend>
                        #[key(choice.feature.key)]
                        for choice in members {
                            choice_row(choice: choice)
                        }
                    </fieldset>
                }
            }
            save_bar()
        </form>
    }
    .boxed())
}

#[component]
async fn choice_row(cx: &Cx, choice: Choice) -> Result<impl View> {
    let feature = choice.feature;
    let id = field_id(FORM, feature.key);
    let help = format!("{id}-help");
    let was = format!("{}={}", feature.key, choice.on);

    Ok(view! {
        <div class="flex items-start gap-3 py-2">
            switch(
                attrs: attributes! {
                    id=(id.as_str())
                    name="on"
                    value=(feature.key)
                    checked=(choice.on)
                    aria-describedby=(help.as_str())
                }
            )
            <div class="flex flex-col gap-1 min-w-0">
                <label class="field-label" for=(id.as_str())>(feature.label)</label>
                <p class="m-0 text-[13px] text-text-2" id=(help.as_str())>
                    (feature.description)
                </p>
            </div>
            <input type="hidden" name="was" value=(was)>
        </div>
    })
}

#[component]
async fn others_section(cx: &Cx, others: &Others) -> Result<impl View> {
    Ok(view! {
        <section class="settings-section mt-10" aria-labelledby="privacy-others-title">
            <h2 class="label" id="privacy-others-title">"What others see"</h2>
            match others {
                Others::Unavailable => {
                    alert(
                        variant: AlertVariant::Destructive,
                        attrs: attributes! { class="error" role="alert" },
                        alert_title(
                            "Your servers couldn't be loaded. Please try again shortly."
                        )
                    )
                }
                Others::Listed { servers, shown } => {
                    if servers.is_empty() {
                        <p class="page-lead">"None of your servers has a bot yet."</p>
                    } else {
                        server_picker(servers: servers, selected: others.server())
                    }
                    shown_profile(shown: shown)
                }
            }
        </section>
    }
    .boxed())
}

#[component]
async fn server_picker(
    cx: &Cx,
    servers: &[Server],
    selected: Option<i64>,
) -> Result<impl View> {
    let options: Vec<SelectOption> = servers
        .iter()
        .map(|server| SelectOption {
            value: server.id.to_string(),
            label: server.name.clone(),
        })
        .collect();
    let selected = selected.map(|id| id.to_string());

    Ok(view! {
        <form method="get" action=(PAGE)>
            select_row(
                form: PREVIEW_FORM,
                name: "server",
                label: "Server",
                selected: selected.as_deref().unwrap_or_default(),
                options: Ok(options),
                empty: "Choose a server"
            )
            <div class="form-actions">
                <button
                    type="submit"
                    class=(button_variants(ButtonVariant::Secondary, ButtonSize::Md))
                >
                    "Show"
                </button>
            </div>
        </form>
    })
}

#[component]
async fn shown_profile(cx: &Cx, shown: &Shown) -> Result<impl View> {
    Ok(view! {
        match shown {
            Shown::Nothing => "",
            Shown::NotYours => {
                <p class="page-lead">"Pick one of your servers."</p>
            }
            Shown::Failed(_) => {
                alert(
                    variant: AlertVariant::Destructive,
                    attrs: attributes! { class="error" role="alert" },
                    alert_title(
                        "Your profile couldn't be loaded. Please try again shortly."
                    )
                )
            }
            Shown::Profile(_, sections) => {
                if sections.is_empty() {
                    <p class="page-lead">"Nothing to show yet."</p>
                }
                #[key(info.feature.key)]
                for (info, section) in sections {
                    profile_section(info: info, section: section)
                }
            }
        }
    }
    .boxed())
}

#[component]
async fn profile_section(
    cx: &Cx,
    info: &SectionInfo,
    section: &Section,
) -> Result<impl View> {
    Ok(view! {
        <div class="flex flex-col gap-2 mt-4">
            <h3 class="m-0 text-[15px] font-semibold">(info.feature.label)</h3>
            if let Some(progress) = &section.progress {
                progress_row(progress: progress)
            }
            if !section.fields.is_empty() {
                <dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 m-0">
                    #[key(field.label)]
                    for field in &section.fields {
                        <dt class="text-text-2">(field.label)</dt>
                        <dd class="m-0 wrap-anywhere">(field.value.as_str())</dd>
                    }
                </dl>
            }
            if !section.badges.is_empty() {
                <ul class="list-none m-0 p-0 flex flex-wrap gap-2">
                    #[key(index)]
                    for (index, badge) in section.badges.iter().enumerate() {
                        badge_pill(badge: badge)
                    }
                </ul>
            }
        </div>
    }
    .boxed())
}

/// Whole percent done, without trusting the numbers.
fn percent(progress: &Progress) -> u8 {
    let of = i128::from(progress.of.max(1));
    let done = i128::from(progress.done).clamp(0, of);

    u8::try_from(done * 100 / of).unwrap_or(100)
}

#[component]
async fn progress_row(cx: &Cx, progress: &Progress) -> Result<impl View> {
    let line = format!(
        "{} ({} / {})",
        progress.label,
        progress.done.format(),
        progress.of.format()
    );

    Ok(view! {
        <p class="m-0">(line.as_str())</p>
        progress(
            value: f32::from(percent(progress)),
            attrs: attributes! { aria-label=(line.as_str()) }
        )
    })
}

#[component]
async fn badge_pill(cx: &Cx, badge: &Badge) -> Result<impl View> {
    let style = format!(
        "background-color: #{:06x}; color: {}",
        badge.colour & 0x00ff_ffff,
        ink(badge.colour)
    );

    Ok(view! {
        <li
            class="inline-block py-0.5 px-2 rounded-control font-medium"
            style=(style)
        >
            (badge.label.as_str())
        </li>
    })
}
