use party::Rating;
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::error::{not_found, see_other};
use topcoat::router::request::uri;
use topcoat::router::response::{IntoResponse, Response};
use topcoat::router::{StatusCode, page, route};
use topcoat::view::{View, ViewExt, attributes, view};
use url::{Url, form_urlencoded};
use zayden_app::applications::Slot;

use super::ADULT_INVITE_TITLE;
use super::layout::public_layout;
use crate::auth::web_state;
use crate::components::alert::{
    AlertVariant,
    alert,
    alert_description,
    alert_title,
};
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::checkbox::checkbox;
use crate::engagement::party::slot_rating;
use crate::guild::seat;

const GUILD_PARAM: &str = "guild";
const BOT_PARAM: &str = "bot";
const CONFIRM_PARAM: &str = "confirm";
const ADULT_CONFIRMED: &str = "adult";

const AUTHORIZE_HOSTS: &[&str] = &[
    "discord.com",
    "www.discord.com",
    "ptb.discord.com",
    "canary.discord.com",
    "discordapp.com",
];

const PRESELECT_KEYS: [&str; 2] = ["guild_id", "disable_guild_select"];

fn requested_guild(cx: &Cx) -> Option<u64> {
    let (_, raw) = form_urlencoded::parse(uri(cx).query()?.as_bytes())
        .find(|(key, _)| key == GUILD_PARAM)?;

    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u64>().ok().filter(|id| *id != 0)
}

fn is_authorize_path(path: &str) -> bool {
    let path = path.trim_end_matches('/');
    let Some(rest) = path.strip_suffix("/oauth2/authorize") else {
        return false;
    };
    rest.strip_prefix("/api").map_or(rest.is_empty(), |version| {
        version.is_empty()
            || version.strip_prefix("/v").is_some_and(|digits| {
                !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
            })
    })
}

fn requested_bot(cx: &Cx) -> Option<String> {
    let (_, raw) = form_urlencoded::parse(uri(cx).query()?.as_bytes())
        .find(|(key, _)| key == BOT_PARAM)?;

    Some(raw.into_owned())
}

fn adult_confirmed(cx: &Cx) -> bool {
    uri(cx).query().is_some_and(|query| {
        form_urlencoded::parse(query.as_bytes())
            .find(|(key, _)| key == CONFIRM_PARAM)
            .is_some_and(|(_, value)| value == ADULT_CONFIRMED)
    })
}

fn adult_href(slot: Slot, guild: Option<u64>) -> String {
    let base = format!("/invite/adult?{BOT_PARAM}={}", slot.as_str());
    guild.map_or_else(|| base.clone(), |id| format!("{base}&{GUILD_PARAM}={id}"))
}

fn authorize_url(address: &str) -> Option<Url> {
    let url = Url::parse(address).ok()?;
    let discord = url.scheme() == "https"
        && url.host_str().is_some_and(|host| AUTHORIZE_HOSTS.contains(&host))
        && is_authorize_path(url.path());

    discord.then_some(url)
}

fn with_client_id(address: &str, application_id: u64) -> Option<String> {
    let mut url = authorize_url(address)?;
    let id = application_id.to_string();

    let mut replaced = false;
    let pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(key, value)| {
            if key == "client_id" {
                replaced = true;
                (key.into_owned(), id.clone())
            } else {
                (key.into_owned(), value.into_owned())
            }
        })
        .collect();
    let mut query = url.query_pairs_mut();
    query.clear().extend_pairs(pairs);
    if !replaced {
        query.append_pair("client_id", &id);
    }
    drop(query);

    Some(url.into())
}

fn preselect(address: &str, guild: u64) -> Option<String> {
    let mut url = authorize_url(address)?;

    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(key, _)| !PRESELECT_KEYS.contains(&key.as_ref()))
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    url.query_pairs_mut()
        .clear()
        .extend_pairs(kept)
        .append_pair("guild_id", &guild.to_string())
        .append_pair("disable_guild_select", "true");

    Some(url.into())
}

#[route(GET)]
pub(crate) async fn invite(cx: &Cx) -> Result<Response> {
    let web = web_state(cx)?;
    let Some(configured) = web.urls.invite.as_deref() else {
        return StatusCode::NOT_FOUND.into_response(cx);
    };
    let address = match requested_bot(cx) {
        None => configured.to_owned(),
        Some(raw) => match seat::parse_bot(&web.app, Some(&raw)) {
            Ok(Slot::Zayden) => configured.to_owned(),
            Ok(slot) => {
                if slot_rating(slot) == Rating::Adult && !adult_confirmed(cx) {
                    return see_other(adult_href(slot, requested_guild(cx)))
                        .into_response(cx);
                }
                let swapped = web
                    .app
                    .default_application_id(slot)
                    .and_then(|id| with_client_id(configured, id));
                let Some(swapped) = swapped else {
                    return StatusCode::NOT_FOUND.into_response(cx);
                };
                swapped
            },
            Err(_) => return StatusCode::NOT_FOUND.into_response(cx),
        },
    };
    let target = requested_guild(cx)
        .and_then(|guild| preselect(&address, guild))
        .unwrap_or(address);

    see_other(target).into_response(cx)
}

#[page("./adult", with(Metadata::new().title(ADULT_INVITE_TITLE)))]
pub(crate) async fn adult_invite(cx: &Cx) -> Result<impl View> {
    let web = web_state(cx)?;
    let slot = requested_bot(cx)
        .and_then(|raw| seat::parse_bot(&web.app, Some(&raw)).ok())
        .filter(|slot| slot_rating(*slot) == Rating::Adult);
    let Some(slot) = slot else {
        return Err(not_found().into());
    };
    let name = slot.name();
    let guild = requested_guild(cx).map(|id| id.to_string());
    let heading = format!("{name} is for adults only (18+)");
    let warning = format!(
        "{name}'s games, questions and GIFs include sexual content. Add {name} only to a server where everyone who can use the bot is 18 or older."
    );
    let confirmation = format!(
        "I confirm this server is for adults and everyone who can use {name} is 18 or older."
    );

    Ok(view! {
        public_layout(
            <div class="legal">
                <h1>(format!("Add {name}"))</h1>
                alert(
                    variant: AlertVariant::Destructive,
                    attrs: attributes! { role="alert" },
                    alert_title((heading.as_str()))
                    alert_description((warning.as_str()))
                )
                <form method="get" action="/invite" class="flex flex-col gap-4 mt-6">
                    <input type="hidden" name=(BOT_PARAM) value=(slot.as_str())>
                    if let Some(guild) = guild.as_deref() {
                        <input type="hidden" name=(GUILD_PARAM) value=(guild)>
                    }
                    <div class="flex items-center gap-2">
                        checkbox(
                            attrs: attributes! {
                                id="adult-ack"
                                name=(CONFIRM_PARAM)
                                value=(ADULT_CONFIRMED)
                                required=""
                            }
                        )
                        <label for="adult-ack">(confirmation.as_str())</label>
                    </div>
                    <div class="flex flex-wrap gap-2">
                        <button
                            type="submit"
                            class=(button_variants(
                                ButtonVariant::Primary,
                                ButtonSize::Md,
                            ))
                        >
                            "Continue to Discord"
                        </button>
                        <a
                            href="/guilds"
                            class=(button_variants(
                                ButtonVariant::Secondary,
                                ButtonSize::Md,
                            ))
                        >
                            "Cancel"
                        </a>
                    </div>
                </form>
            </div>
        )
    }
    .boxed())
}
