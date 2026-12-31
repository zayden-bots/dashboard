//! Server settings and the AI Chat, Family, Honeypot, LFG, Logs, Marketplace,
//! Music and Temp voice pages through the app router, against Postgres and a
//! stand-in Discord API.
//!
//! Sessions and Discord guild lists come from seeded caches. The bot's
//! Discord client talks to a local server that answers the channel, role,
//! thread and channel-creation endpoints the sections use and records every
//! request. Stored settings are read directly before the markup is checked,
//! so a database fault fails with its own error.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;

use http_body_util::BodyExt;
use secrecy::SecretString;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use topcoat::asset::{AssetBundle, RouterBuilderAssetExt};
use topcoat::router::request::Request;
use topcoat::router::response::Response;
use topcoat::router::{Body, Router, StatusCode, header};
use twilight_model::guild::Permissions;
use twilight_model::id::Id;
use twilight_model::user::CurrentUserGuild;
use web::auth::SessionUser;
use web::components::brand::LOGO;
use web::document::{PENDING_SUBMIT, STYLESHEET};
use web::guild::settings::MARKET_TAGS;
use web::state::{DiscordState, SessionIdentity, SessionUsersCache, WebState};
use zayden_app::applications::{ApplicationStore, NewApplication, Slot};
use zayden_app::config::BotConfig;
use zayden_app::mod_log::{self, Channels, Choice, LOG_TASK, LogPayload, Source};
use zayden_app::state::AppState as ZaydenAppState;
use zayden_app::tasks::ScheduledTasks;

mod canonical;
mod support;

use canonical::canonical;

type TestResult<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

const MEMBER: &str = "session=member-token";
const FORM: &str = "application/x-www-form-urlencoded";
const SELECT: &str = "h-9 max-md:h-11 w-full appearance-none items-center rounded-lg border border-input bg-popover pr-8 pl-3 text-left text-sm transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 aria-invalid:border-destructive aria-invalid:focus-visible:ring-destructive focus-visible:ring-offset-background disabled:pointer-events-none [&amp;::picker(select)]:[appearance:base-select] [&amp;::picker(select)]:mt-1 [&amp;::picker(select)]:rounded-lg [&amp;::picker(select)]:border [&amp;::picker(select)]:border-border [&amp;::picker(select)]:bg-popover [&amp;::picker(select)]:p-1 [&amp;::picker(select)]:text-popover-foreground [&amp;::picker(select)]:shadow-sm [&amp;::picker-icon]:hidden [&amp;_optgroup>legend]:px-2 [&amp;_optgroup>legend]:py-1.5 [&amp;_optgroup>legend]:text-xs [&amp;_optgroup>legend]:font-medium [&amp;_optgroup>legend]:text-muted-foreground [&amp;_optgroup>legend]:cursor-default [&amp;_optgroup>legend]:select-none [&amp;_option]:flex [&amp;_option]:items-center [&amp;_option]:gap-2 [&amp;_option]:rounded-md [&amp;_option]:px-2 [&amp;_option]:py-1.5 [&amp;_option]:text-sm [&amp;_option]:outline-none [&amp;_option:hover]:bg-foreground/5 [&amp;_option:focus]:bg-foreground/5 [&amp;_option:checked]:font-medium [&amp;_option::checkmark]:order-1 [&amp;_option::checkmark]:ml-auto [&amp;_option::checkmark]:size-4 [&amp;_option::checkmark]:shrink-0 [&amp;_option::checkmark]:content-[''] [&amp;_option::checkmark]:bg-muted-foreground [&amp;_option::checkmark]:[mask-size:100%_100%] [&amp;_option::checkmark]:[mask-image:var(--select-checkmark)]";
const CHEVRON: &str = r#"<svg aria-hidden="true" viewBox="0 0 24 24" width="1em" style="vertical-align: -0.125em" height="1em" class="pointer-events-none absolute top-1/2 right-3 size-4 -translate-y-1/2 text-muted-foreground transition-transform"><g fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="2"><path d="m6 9 6 6 6-6"/></g></svg>"#;

/// Two connections per test pool keep the binary inside `sqlx::test`'s
/// 20-permit master pool (see `tests/shell_pages.rs`).
const TEST_POOL_CONNECTIONS: u32 = 2;

#[derive(Clone, Debug)]
struct Hit {
    method: String,
    path: String,
}

struct Reply {
    method: &'static str,
    path: String,
    status: u16,
    body: String,
}

#[derive(Clone)]
struct Discord {
    addr: String,
    hits: Arc<Mutex<Vec<Hit>>>,
    replies: Arc<Mutex<Vec<Reply>>>,
}

impl Discord {
    fn start() -> TestResult<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let discord = Self {
            addr: listener.local_addr()?.to_string(),
            hits: Arc::default(),
            replies: Arc::default(),
        };

        let served = discord.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let served = served.clone();
                thread::spawn(move || {
                    let _ = served.serve(stream);
                });
            }
        });

        Ok(discord)
    }

    fn serve(&self, stream: TcpStream) -> std::io::Result<()> {
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut stream = stream;

        let mut request_line = String::new();
        reader.read_line(&mut request_line)?;
        let mut request = request_line.split_whitespace();
        let method = request.next().unwrap_or_default().to_owned();
        let target = request.next().unwrap_or_default().to_owned();

        let mut length = 0;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("content-length")
            {
                length = value.trim().parse::<usize>().unwrap_or(0);
            }
        }
        let mut body = vec![0_u8; length];
        reader.read_exact(&mut body)?;

        let path = target
            .split('?')
            .next()
            .unwrap_or_default()
            .trim_start_matches("/api/v10")
            .to_owned();
        let (status, reply) = self.answer(&method, &path);
        locked(&self.hits).push(Hit { method, path });

        let response = format!(
            "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n\
             content-length: {}\r\nconnection: close\r\n\r\n{reply}",
            reply.len()
        );
        stream.write_all(response.as_bytes())
    }

    fn answer(&self, method: &str, path: &str) -> (u16, String) {
        locked(&self.replies)
            .iter()
            .rev()
            .find(|r| r.method == method && r.path == path)
            .map_or_else(
                || (404, r#"{"message":"Unknown","code":0}"#.to_owned()),
                |r| (r.status, r.body.clone()),
            )
    }

    fn reply(&self, method: &'static str, path: &str, status: u16, body: &str) {
        locked(&self.replies).push(Reply {
            method,
            path: path.to_owned(),
            status,
            body: body.to_owned(),
        });
    }

    fn count(&self, method: &str, path: &str) -> usize {
        locked(&self.hits)
            .iter()
            .filter(|h| h.method == method && h.path == path)
            .count()
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn channel_json(id: u64, name: &str, kind: u8, position: u32) -> String {
    format!(
        r#"{{"id":"{id}","type":{kind},"name":"{name}","position":{position},"guild_id":"7"}}"#
    )
}

fn role_json(id: u64, name: &str, position: i64) -> String {
    format!(
        r#"{{"color":0,"colors":{{"primary_color":0}},"hoist":false,"id":"{id}","managed":false,"mentionable":false,"name":"{name}","permissions":"0","position":{position},"flags":0}}"#
    )
}

fn list(items: &[String]) -> String {
    format!("[{}]", items.join(","))
}

/// A channel of guild 7 with one role overwrite.
fn overwritten_json(
    id: u64,
    name: &str,
    role: u64,
    allow: Permissions,
    deny: Permissions,
) -> String {
    format!(
        r#"{{"id":"{id}","type":0,"name":"{name}","position":0,"guild_id":"7","permission_overwrites":[{{"id":"{role}","type":0,"allow":"{}","deny":"{}"}}]}}"#,
        allow.bits(),
        deny.bits()
    )
}

const CAN_LOG: Permissions = Permissions::VIEW_CHANNEL
    .union(Permissions::SEND_MESSAGES)
    .union(Permissions::EMBED_LINKS);

/// Guild 7's roles, with what Mods may do; @everyone may do nothing.
fn serve_roles(discord: &Discord, mods: Permissions) {
    let mods = role_json(200, "Mods", 2).replace(
        r#""permissions":"0""#,
        &format!(r#""permissions":"{}""#, mods.bits()),
    );
    let roles =
        list(&[role_json(7, "@everyone", 0), role_json(201, "Members", 1), mods]);
    discord.reply("GET", "/guilds/7/roles", 200, &roles);
}

/// The bot (application and user 1) in guild 7. It holds Mods, the one role
/// that may view, post, embed and read the audit log.
fn serve_bot(discord: &Discord) {
    serve_roles(discord, CAN_LOG | Permissions::VIEW_AUDIT_LOG);
    discord.reply(
        "GET",
        "/users/@me",
        200,
        r#"{"accent_color":null,"avatar":null,"banner":null,"bot":true,"discriminator":"0","id":"1","mfa_enabled":false,"username":"Zayden"}"#,
    );
    discord.reply(
        "GET",
        "/guilds/7/members/1",
        200,
        r#"{"communication_disabled_until":null,"deaf":false,"flags":0,"joined_at":null,"mute":false,"nick":null,"roles":["200"],"user":{"accent_color":null,"avatar":null,"avatar_decoration":null,"avatar_decoration_data":null,"banner":null,"discriminator":"0","id":"1","username":"Zayden"}}"#,
    );
}

/// Makes application 1 the bot that serves every guild, so log entries queue.
async fn register_bot(pool: &PgPool) -> TestResult {
    ApplicationStore::register_default(pool, &NewApplication {
        application_id: 1,
        slot: Slot::Zayden,
        bot_user_id: 1,
        name: "Zayden",
        avatar: None,
    })
    .await?;
    Ok(())
}

async fn choose(
    pool: &PgPool,
    guild: i64,
    picks: &[(Source, Choice)],
) -> TestResult {
    let mut conn = pool.acquire().await?;
    for &(source, choice) in picks {
        mod_log::choose(&mut conn, guild, source, choice).await?;
    }
    Ok(())
}

/// The stored choices of All and then of every source, in `Source::EACH` order.
async fn choices(pool: &PgPool, guild: i64) -> TestResult<[Choice; 13]> {
    let channels = Channels::load(pool, guild).await?;
    Ok([
        Source::All,
        Source::Infractions,
        Source::Honeypot,
        Source::RoleGrants,
        Source::Tickets,
        Source::Settings,
        Source::Marketplace,
        Source::MarketplaceReports,
        Source::Server,
        Source::Members,
        Source::Joins,
        Source::Voice,
        Source::Messages,
    ]
    .map(|source| channels.choice(source)))
}

/// The queued log entries as channel and message, by channel. They are removed,
/// so the next call sees only newer ones.
async fn queued_logs(pool: &PgPool) -> TestResult<Vec<(i64, String)>> {
    let mut entries = Vec::new();
    for task in ScheduledTasks::claim_due(pool, 1, &[LOG_TASK], 20).await? {
        let payload: LogPayload = task.payload()?;
        entries.push((payload.channel, payload.message.to_string()));
        ScheduledTasks::complete(pool, &task).await?;
    }
    entries.sort();
    Ok(entries)
}

/// The logs form with these picks, other bots' actions logged and accounts
/// marked as new for a week.
fn logs_body(picks: [&str; 13]) -> String {
    let [
        all,
        infractions,
        honeypot,
        roles,
        tickets,
        settings,
        market,
        reports,
        server,
        members,
        joins,
        voice,
        messages,
    ] = picks;
    format!(
        "guild=7&all={all}&infractions={infractions}&honeypot={honeypot}&role_grants={roles}&tickets={tickets}&settings={settings}&marketplace={market}&marketplace_reports={reports}&server={server}&members={members}&joins={joins}&voice={voice}&messages={messages}&skip_bots=false&young_account_days=7"
    )
}

/// Guild 7: text, announcement, category, voice and forum channels and two
/// roles besides @everyone. Guild 9 lists its channels but fails its roles.
fn serve_guilds(discord: &Discord) {
    let channels = list(&[
        channel_json(103, "lobby", 2, 3),
        channel_json(100, "rules", 0, 0),
        channel_json(102, "Voice", 4, 2),
        channel_json(101, "news", 5, 1),
        channel_json(104, "help", 15, 4),
    ]);
    let roles = list(&[
        role_json(7, "@everyone", 0),
        role_json(201, "Members", 1),
        role_json(200, "Mods", 2),
    ]);
    discord.reply("GET", "/guilds/7/channels", 200, &channels);
    discord.reply("GET", "/guilds/7/roles", 200, &roles);
    discord.reply("GET", "/guilds/9/channels", 200, &channels);
    discord.reply("GET", "/guilds/9/roles", 500, r#"{"message":"boom","code":0}"#);
    discord.reply(
        "GET",
        "/guilds/10/channels",
        500,
        r#"{"message":"boom","code":0}"#,
    );
    discord.reply("GET", "/guilds/10/roles", 200, &roles);
    discord.reply(
        "GET",
        "/channels/300",
        200,
        r#"{"id":"300","type":11,"name":"raids","guild_id":"7","parent_id":"104"}"#,
    );
    discord.reply(
        "GET",
        "/channels/301",
        200,
        r#"{"id":"301","type":11,"name":"elsewhere","guild_id":"8","parent_id":"1"}"#,
    );
    discord.reply(
        "POST",
        "/guilds/7/channels",
        201,
        r#"{"id":"400","type":2,"name":"➕ Creator Channel","position":5,"guild_id":"7","parent_id":"102"}"#,
    );
}

fn bundle_dir() -> TestResult<PathBuf> {
    static DIR: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    DIR.get_or_init(|| write_bundle().map_err(|e| e.to_string()))
        .clone()
        .map_err(Into::into)
}

fn write_bundle() -> TestResult<PathBuf> {
    let dir = std::env::temp_dir()
        .join(format!("web-settings-a-assets-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let assets = [
        ("tailwind-0123456789abcdef.css", "text/css", STYLESHEET.id().as_u64()),
        (
            "topcoat-0123456789abcdef.js",
            "text/javascript",
            topcoat::runtime::SCRIPT.id().as_u64(),
        ),
        (
            "pending-submit-0123456789abcdef.js",
            "text/javascript",
            PENDING_SUBMIT.id().as_u64(),
        ),
        ("logo-0123456789abcdef.png", "image/png", LOGO.id().as_u64()),
    ];
    let mut manifest = String::from("version = 1\n");
    for (file, content_type, id) in assets {
        std::fs::write(dir.join(file), "")?;
        write!(
            manifest,
            "\n[[assets]]\nid = {id}\nfile = \"{file}\"\nhash = \"0\"\ncontent_type = \"{content_type}\"\n"
        )?;
    }
    std::fs::write(dir.join("manifest.toml"), manifest)?;
    Ok(dir)
}

fn config() -> BotConfig {
    BotConfig {
        discord_token: SecretString::from("test-bot-token"),
        bungie_api_key: None,
        ai_provider_key: None,
        google_api_key: None,
        discord_client_secret: Some(SecretString::from("test-client-secret")),
        spotify: None,
        ai_api_endpoint: String::new(),
        ai_model: String::new(),
        ai_model_structured: String::new(),
        ai_model_pro: String::new(),
        bot_owner: 0,
        zayden_guild: 0,
        llamad2_guild: 0,
        zayden_id: 1,
        maria_id: None,
        auto_leave: false,
        error_log_webhook: None,
        normal_log_webhook: None,
        cf_proxy_url: None,
        deadlock_api_key: None,
        youtube_cookies: None,
        palworld_paldex_url: None,
        palworld_palcalc_url: None,
        palworld_save_dir: None,
        palworld_uploads_dir: PathBuf::new(),
        pelican: None,
        jellyfin: None,
        hosting: None,
        redirect_uri: "http://localhost:3000/auth/callback".to_owned(),
        dashboard_url: "http://localhost:3000".to_owned(),
        bind_addr: "127.0.0.1:0".to_owned(),
        invite_url: None,
        upgrade_url: None,
        kofi_verification_token: None,
        patreon: None,
        youtube: None,
        discord_sku_pro: None,
        discord_sku_ultra: None,
        radio_stations: Arc::from(Vec::new()),
    }
}

fn guild(id: u64, permissions: Permissions) -> CurrentUserGuild {
    CurrentUserGuild {
        id: Id::new(id),
        name: format!("Guild {id}"),
        icon: None,
        owner: false,
        permissions,
        features: Vec::new(),
    }
}

async fn test_pool(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) -> TestResult<PgPool> {
    Ok(options.max_connections(TEST_POOL_CONNECTIONS).connect_with(connect).await?)
}

struct Harness {
    router: Router,
    app: Arc<ZaydenAppState>,
    discord: Discord,
}

async fn harness(pool: &PgPool) -> TestResult<Harness> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let discord = Discord::start()?;
    serve_guilds(&discord);
    let config = config();
    let app = Arc::new(ZaydenAppState::new(pool.clone(), &config));
    let mut state = WebState::new(Arc::clone(&app), &config)?;
    state.discord = DiscordState {
        http: Arc::new(
            twilight_http::Client::builder()
                .token("test-bot-token".to_owned())
                .proxy(discord.addr.clone(), true)
                .ratelimiter(None)
                .build(),
        ),
        user_guilds: state.discord.user_guilds,
        users: state.discord.users,
        member_names: state.discord.member_names,
        member_cards: state.discord.member_cards,
        server_names: state.discord.server_names,
    };
    state
        .sessions
        .insert("member-token".to_owned(), SessionIdentity {
            user_id: 41,
            access_token: "member-token-access".to_owned(),
        })
        .await;
    seed_users(&state.discord.users, &[41]).await;
    state
        .discord
        .user_guilds
        .insert(
            41,
            Arc::from([
                guild(7, Permissions::MANAGE_GUILD),
                guild(8, Permissions::SEND_MESSAGES),
                guild(9, Permissions::ADMINISTRATOR),
                guild(10, Permissions::ADMINISTRATOR),
            ]),
        )
        .await;

    let base =
        web::router().assets(AssetBundle::load_dir(bundle_dir()?)?).with(state);
    Ok(Harness { router: base.build(), app, discord })
}

impl Harness {
    async fn get(&self, path: &str, cookie: Option<&str>) -> TestResult<Response> {
        let mut request = Request::get(path);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        Ok(self.router.handle(request.body(Body::empty())?).await)
    }

    async fn post(
        &self,
        path: &str,
        body: &str,
        cookie: Option<&str>,
    ) -> TestResult<Response> {
        let mut request = Request::post(path).header(header::CONTENT_TYPE, FORM);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        Ok(self.router.handle(request.body(Body::from(body.to_owned()))?).await)
    }

    async fn page(&self, path: &str) -> TestResult<String> {
        let response = self.get(path, Some(MEMBER)).await?;
        if response.status() != StatusCode::OK {
            return Err(format!("{path} answered {}", response.status()).into());
        }
        body_text(response).await
    }

    /// Posts `body` and returns the re-rendered page, checking its status.
    async fn submit(
        &self,
        path: &str,
        body: &str,
        status: StatusCode,
    ) -> TestResult<String> {
        let response = self.post(path, body, Some(MEMBER)).await?;
        if response.status() != status {
            let got = response.status();
            let html = body_text(response).await?;
            return Err(format!("{path} {body} answered {got}: {html}").into());
        }
        body_text(response).await
    }
}

async fn body_text(response: Response) -> TestResult<String> {
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok(normalize(&String::from_utf8(bytes.to_vec())?))
}

/// Drops comments and runtime binding attributes, which the browser does not
/// show.
fn normalize(html: &str) -> String {
    let html = strip(html, "<!--", |rest| {
        rest.split_once("-->").map_or("", |(_, tail)| tail)
    });
    strip(&html, " data-topcoat-", |rest| {
        rest.split_once("=\"")
            .and_then(|(_, value)| value.split_once('"'))
            .map_or("", |(_, tail)| tail)
    })
}

fn strip<'a>(
    html: &'a str,
    start: &str,
    skip: impl Fn(&'a str) -> &'a str,
) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some((before, after)) = rest.split_once(start) {
        out.push_str(before);
        rest = skip(after);
    }
    out.push_str(rest);
    out
}

fn count(html: &str, needle: &str) -> usize {
    html.matches(needle).count()
}

fn location(response: &Response) -> Option<&str> {
    response.headers().get(header::LOCATION).and_then(|v| v.to_str().ok())
}

/// The page's `main`, from the page header to the end of the page div.
fn main_content(html: &str) -> &str {
    html.split_once(r#"<main id="main" class="app-main" tabindex="-1">"#)
        .and_then(|(_, rest)| rest.split_once("</main>"))
        .map_or("", |(main, _)| main)
}

/// The `name=value` pair of the flash cookie a response sets.
fn flash_cookie(response: &Response) -> Option<String> {
    response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find(|value| value.starts_with("flash=") && !value.starts_with("flash=;"))
        .and_then(|value| value.split(';').next())
        .map(str::to_owned)
}

impl Harness {
    /// Posts `body`, checks the 303 to `target` (fragment included), and opens
    /// the page there carrying the flash the redirect set.
    async fn redirected(
        &self,
        path: &str,
        body: &str,
        target: &str,
    ) -> TestResult<String> {
        let response = self.post(path, body, Some(MEMBER)).await?;
        if response.status() != StatusCode::SEE_OTHER
            || location(&response) != Some(target)
        {
            let got = (response.status(), location(&response).map(str::to_owned));
            let html = body_text(response).await?;
            return Err(format!("{path} {body} answered {got:?}: {html}").into());
        }
        let flash = flash_cookie(&response).ok_or("the redirect set no flash")?;
        let page = target.split('#').next().unwrap_or(target);
        let response = self.get(page, Some(&format!("{MEMBER}; {flash}"))).await?;
        if response.status() != StatusCode::OK {
            return Err(format!("{page} answered {}", response.status()).into());
        }
        body_text(response).await
    }
}

/// The markup of the `tag` element whose `id` is `id`, through its end tag.
fn element<'a>(html: &'a str, tag: &str, id: &str) -> Option<&'a str> {
    let at = html.find(&format!(r#"id="{id}""#))?;
    let start = html.get(..at)?.rfind(&format!("<{tag}"))?;
    let rest = html.get(start..)?;
    let end = rest.find(&format!("</{tag}>")).map_or_else(
        || rest.find('>').map(|end| end + 1),
        |end| Some(end + tag.len() + 3),
    )?;
    rest.get(..end)
}

/// The value of the selected option of the select with id `id`.
fn selected<'a>(html: &'a str, id: &str) -> Option<&'a str> {
    let select = element(html, "select", id)?;
    let option = select.get(..select.find(r#" selected="">"#)?)?;
    let option = option.get(option.rfind("<option")?..)?;
    option
        .split_once(r#"value=""#)
        .and_then(|(_, rest)| rest.split_once('"'))
        .map(|(value, _)| value)
}

/// The `value` attribute of the input with id `id`.
fn value<'a>(html: &'a str, id: &str) -> Option<&'a str> {
    let input = element(html, "input", id)?;
    input
        .split_once(r#" value=""#)
        .and_then(|(_, rest)| rest.split_once('"'))
        .map(|(value, _)| value)
}

/// The text between `open` and the next `close`.
fn between<'a>(html: &'a str, open: &str, close: &str) -> Option<&'a str> {
    html.split_once(open)?.1.split_once(close).map(|(text, _)| text)
}

/// The inline error of field `id`.
fn field_error<'a>(html: &'a str, id: &str) -> Option<&'a str> {
    between(html, &format!(r#"<p class="field-error" id="{id}-error">"#), "</p>")
}

const ERROR_ALERT: &str = "grid w-full grid-cols-[0_1fr] items-start gap-y-1 rounded-lg border bg-background px-4 py-3 text-sm has-[>svg]:grid-cols-[1rem_1fr] has-[>svg]:gap-x-3 [&amp;>svg]:size-4 [&amp;>svg]:translate-y-0.5 border-destructive/50 text-destructive";
const ALERT_TITLE: &str = r#"<p class="col-start-2 font-medium tracking-tight">"#;
const FLASH_TEXT: &str = r#"<span class="text-text">"#;
const FIELD_HELP: &str = "m-0 text-[13px] text-text-2";
const LAMP_WRAP: &str = "inline-flex items-center gap-2 whitespace-nowrap";
const LAMP_DOT: &str =
    "inline-block w-[10px] h-[10px] shrink-0 box-border rounded-(--radius-full)";
const LAMP_OFF: &str = "inline-block w-[10px] h-[10px] shrink-0 box-border rounded-(--radius-full) border-2 border-solid border-line bg-transparent";
const ERROR_PANEL: &str = "flex flex-col gap-3 max-w-(--form-max) p-6 border border-solid border-danger rounded-panel bg-surface-1";
const ROW_ACTIONS: &str = "flex flex-wrap items-center gap-2";

/// The reason at the top of form `form`: the title of the alert that
/// carries the form's summary id.
fn summary<'a>(html: &'a str, form: &str) -> Option<&'a str> {
    let (_, rest) = html.split_once(&format!(r#" id="{form}-summary""#))?;
    between(rest, ALERT_TITLE, "</p>")
}

/// `html` holds the full summary alert of form `form` with `reason`.
fn has_summary(html: &str, form: &str, reason: &str) -> bool {
    canonical(html).contains(&canonical(&format!(
        r#"<div class="{ERROR_ALERT} error" id="{form}-summary" role="alert" tabindex="-1" autofocus="">{ALERT_TITLE}{reason}</p></div>"#
    )))
}

/// The result line in the save bar of form `form`.
fn bar_flash<'a>(html: &'a str, form: &str) -> Option<&'a str> {
    let form = element(html, "form", form)?;
    between(form.split_once(r#"<div class="save-bar""#)?.1, FLASH_TEXT, "</span>")
}

/// The result line at the top of the page.
fn top_flash(html: &str) -> Option<&str> {
    let region =
        between(html, r#"<div class="flash-region" role="status">"#, "</div>")?;
    between(region, FLASH_TEXT, "</span>")
}

/// Element ids that appear more than once.
fn duplicate_ids(html: &str) -> Vec<String> {
    let mut ids: Vec<&str> = html
        .split(r#" id=""#)
        .skip(1)
        .filter_map(|rest| rest.split_once('"').map(|(id, _)| id))
        .collect();
    ids.sort_unstable();
    let mut duplicates: Vec<String> = ids
        .windows(2)
        .filter_map(|pair| match pair {
            [first, second] if first == second => Some((*first).to_owned()),
            _ => None,
        })
        .collect();
    duplicates.dedup();
    duplicates
}

/// Every control in `main` has a label bound to it.
fn assert_labelled(html: &str, ids: &[&str]) {
    for id in ids {
        assert!(
            html.contains(&format!(r#"for="{id}""#)),
            "no label for {id}: {html}"
        );
        assert!(html.contains(&format!(r#"id="{id}""#)), "no control {id}: {html}");
    }
}

fn title(label: &str) -> String {
    format!("<title>{label} - Zayden Dashboard</title>")
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn every_page_renders_its_stored_settings(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    let settings = &app.app.settings;

    settings
        .channels
        .update_unlogged(7, |p| {
            p.rules_channel_id = Some(100);
            p.spoiler_channel_id = Some(999);
        })
        .await
        .unwrap();
    settings
        .roles
        .update_unlogged(7, |p| p.sleep_role_id = Some(201))
        .await
        .unwrap();
    assert_eq!(settings.channels.get(7).await.unwrap().rules_channel_id, Some(100));

    let html = app.page("/guild/7/settings").await.unwrap();
    assert!(html.contains(&title("Server settings")), "{html}");
    assert_eq!(
        count(
            &canonical(&html),
            &canonical(
                r#"<a href="/guild/7/settings" class="nav-link" aria-current="page">"#
            )
        ),
        2,
        "{html}"
    );
    let main = main_content(&html);
    assert!(main.starts_with(r#"<div class="page"><div class="page-header"><div><h1>Server settings</h1><p class="page-lead">Server-wide channels and roles the rest of Zayden points at.</p></div></div><div class="flash-region" role="status"></div><form id="server-settings" method="post" action="/guild/7/settings" data-pending="" data-dirty-guard=""><input type="hidden" name="guild" value="7"><fieldset class="settings-section"><legend>Channels</legend>"#), "{main}");
    assert_eq!(count(main, "<form"), 1, "one form, one save: {main}");
    assert_eq!(count(main, r#"class="save-bar""#), 1, "{main}");
    assert!(!main.contains("lamp"), "server settings has no module lamp: {main}");
    assert!(main.contains(r#"<p class="field-hint">Zayden's role must be above the roles it assigns. In Discord, drag it above them under Server Settings &gt; Roles.</p>"#) || main.contains("Zayden's role must be above the roles it assigns."), "{main}");
    assert_eq!(selected(main, "server-settings-rules-channel-id"), Some("100"));
    assert_eq!(selected(main, "server-settings-general-channel-id"), Some(""));
    assert_eq!(selected(main, "server-settings-spoiler-channel-id"), Some("999"));
    assert!(
        main.contains(r#"<option value="999" selected="">Unknown (999)</option>"#),
        "{main}"
    );
    assert_eq!(selected(main, "server-settings-sleep-role-id"), Some("201"));
    assert_labelled(main, &[
        "server-settings-rules-channel-id",
        "server-settings-general-channel-id",
        "server-settings-spoiler-channel-id",
        "server-settings-artist-role-id",
        "server-settings-sleep-role-id",
        "server-settings-verified-role-id",
    ]);
    assert_eq!(duplicate_ids(&html), Vec::<String>::new());

    settings
        .ai
        .update_unlogged(7, |p| {
            p.enabled = true;
            p.channel_id = Some(101);
        })
        .await
        .unwrap();
    let html = app.page("/guild/7/ai").await.unwrap();
    assert!(html.contains(&title("AI Chat")), "{html}");
    assert_eq!(
        count(
            &canonical(&html),
            &canonical(
                r#"<a href="/guild/7/ai" class="nav-link" aria-current="page"><span>AI Chat</span></a>"#
            )
        ),
        2,
        "{html}"
    );
    let main = main_content(&html);
    assert!(main.contains(&format!(r#"<div class="{ROW_ACTIONS}"><span class="{LAMP_WRAP}"><span class="lamp-on {LAMP_DOT}" aria-hidden="true"></span><span class="lamp-text">On</span></span></div>"#)), "the lamp shows the setting, with no second control: {main}");
    assert!(!main.contains(r#"role="switch""#), "{main}");
    assert_eq!(selected(main, "ai-settings-enabled"), Some("true"));
    assert_eq!(selected(main, "ai-settings-channel-id"), Some("101"));
    assert_labelled(main, &["ai-settings-enabled", "ai-settings-channel-id"]);
    assert_eq!(duplicate_ids(&html), Vec::<String>::new());

    let html = app.page("/guild/7/family").await.unwrap();
    assert!(html.contains(&title("Family")), "{html}");
    let main = main_content(&html);
    assert!(main.contains(r#"<p class="field-hint">Not synced yet: this module's state appears once the bot is in the server and has synced its commands.</p>"#), "{main}");
    assert!(main.contains(&format!(r#"<span class="lamp-sync {LAMP_DOT}" aria-hidden="true"></span><span class="lamp-text">Not synced</span>"#)), "{main}");
    assert!(!main.contains(r#"role="switch""#), "no switch before a sync: {main}");
    assert_eq!(value(main, "family-settings-max-partners"), Some("1"));
    assert!(
        canonical(main).contains(
            r#"min="1" name="max_partners" required="" step="1" type="number" value="1""#
        ),
        "{main}"
    );
    assert!(main.contains(&format!(r#"<p class="{FIELD_HELP}" id="family-settings-max-partners-help">At least 1.</p>"#)), "{main}");

    let honeypot = settings.honeypot.get(7).await.unwrap();
    assert_eq!((honeypot.purge_seconds, honeypot.points), (86_400, 2));
    let html = app.page("/guild/7/honeypot").await.unwrap();
    assert!(html.contains(&title("Honeypot")), "{html}");
    let main = main_content(&html);
    assert_eq!(value(main, "honeypot-settings-purge-seconds"), Some("86400"));
    assert!(canonical(main).contains(r#"max="604800" min="0""#), "{main}");
    assert_eq!(value(main, "honeypot-settings-points"), Some("2"));
    assert!(canonical(main).contains(r#"max="5" min="0" name="points""#), "{main}");
    assert_eq!(selected(main, "honeypot-settings-exempt-admins"), Some("false"));
    assert_labelled(main, &[
        "honeypot-settings-channel-id",
        "honeypot-settings-purge-seconds",
        "honeypot-settings-points",
        "honeypot-settings-exempt-admins",
        "honeypot-settings-exempt-role-id",
    ]);

    let html = app.page("/guild/7/marketplace").await.unwrap();
    assert!(html.contains(&title("Marketplace")), "{html}");
    let main = main_content(&html);
    assert_eq!(value(main, "marketplace-settings-min-member-days"), Some("30"));
    assert_eq!(value(main, "marketplace-settings-daily-posts"), Some("3"));
    assert_eq!(selected(main, "marketplace-settings-trial-mode"), Some("true"));
    assert_eq!(selected(main, "marketplace-settings-log-channel-id"), Some(""));
    assert_eq!(selected(main, "marketplace-settings-report-channel-id"), Some(""));
    assert_eq!(selected(main, "marketplace-settings-report-role-id"), Some(""));
    assert_labelled(main, &[
        "marketplace-settings-forum-id",
        "marketplace-settings-trader-role-id",
        "marketplace-settings-log-channel-id",
        "marketplace-settings-report-channel-id",
        "marketplace-settings-report-role-id",
        "marketplace-settings-min-member-days",
        "marketplace-settings-daily-posts",
        "marketplace-settings-trial-mode",
        "marketplace-settings-tag-sell",
        "marketplace-settings-tag-oceania",
    ]);
    assert_eq!(duplicate_ids(&html), Vec::<String>::new());

    settings
        .lfg
        .update_unlogged(7, |p| {
            p.lfg_role_id = Some(200);
            p.lfg_scheduled_thread_id = Some(300);
        })
        .await
        .unwrap();
    let html = app.page("/guild/7/lfg").await.unwrap();
    assert!(html.contains(&title("LFG")), "{html}");
    let main = main_content(&html);
    assert!(!main.contains("lamp"), "LFG has no module: {main}");
    assert_eq!(selected(main, "lfg-settings-lfg-role-id"), Some("200"));
    assert_eq!(value(main, "lfg-settings-lfg-scheduled-thread-id"), Some("300"));
    assert!(
        canonical(main).contains(
            r#"inputmode="numeric" name="lfg_scheduled_thread_id" pattern="[0-9]*""#
        ),
        "{main}"
    );

    app.app.modules.set(7, Slot::Zayden, "music", true).await.unwrap();
    let html = app.page("/guild/7/music").await.unwrap();
    assert!(html.contains(&title("Music")), "{html}");
    let main = main_content(&html);
    assert!(main.contains(&format!(r#"<form class="{ROW_ACTIONS}" method="post" action="/guild/7/music/module" data-pending=""><input type="hidden" name="guild" value="7"><span class="{LAMP_WRAP}"><span class="lamp-on {LAMP_DOT}" aria-hidden="true"></span><span class="lamp-text" data-pending-text="Saving…">On</span></span><button type="submit" class="switch" role="switch" aria-checked="true" aria-label="Music module" name="enabled" value="false"><span class="switch-thumb" aria-hidden="true"></span></button></form>"#)), "{main}");
    assert_eq!(value(main, "music-settings-auto-disconnect-secs"), Some("120"));
    assert_eq!(selected(main, "music-settings-announce-now-playing"), Some("true"));

    settings
        .temp_voice
        .update_unlogged(7, |p| p.temp_voice_category = Some(102))
        .await
        .unwrap();
    let html = app.page("/guild/7/temp-voice").await.unwrap();
    assert!(html.contains(&title("Temp voice")), "{html}");
    let main = main_content(&html);
    assert_eq!(
        selected(main, "temp-voice-settings-temp-voice-category"),
        Some("102")
    );
    assert_eq!(selected(main, "temp-voice-create-temp-voice-category"), Some("102"));
    assert_eq!(
        selected(main, "temp-voice-settings-temp-voice-creator-channel"),
        Some("")
    );
    assert!(main.contains(r#"<form id="temp-voice-create" method="post" action="/guild/7/temp-voice/create" data-pending="">"#), "{main}");
    assert!(main.contains(&format!(r#"<button type="submit" class="{}" data-pending-label="Creating…">Create creator channel</button>"#, support::btn("secondary"))), "{main}");
    assert_eq!(
        duplicate_ids(&html),
        Vec::<String>::new(),
        "two forms post the same field name"
    );

    assert_eq!(app.discord.count("POST", "/guilds/7/channels"), 0);
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn saves_redirect_with_the_result_in_the_save_bar(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    let settings = &app.app.settings;

    let html = app
        .redirected(
            "/guild/7/settings",
            "guild=7&rules_channel_id=101&general_channel_id=&spoiler_channel_id=104&artist_role_id=&sleep_role_id=200&verified_role_id=",
            "/guild/7/settings#server-settings",
        )
        .await
        .unwrap();
    let channels = settings.channels.get(7).await.unwrap();
    assert_eq!(
        (
            channels.rules_channel_id,
            channels.general_channel_id,
            channels.spoiler_channel_id
        ),
        (Some(101), None, Some(104))
    );
    assert_eq!(settings.roles.get(7).await.unwrap().sleep_role_id, Some(200));
    assert_eq!(bar_flash(&html, "server-settings"), Some("Server settings saved."));
    assert_eq!(top_flash(&html), None);
    assert_eq!(selected(&html, "server-settings-rules-channel-id"), Some("101"));
    assert!(
        html.contains(r#"<p class="flash flash-success" data-flash="">"#),
        "{html}"
    );
    let html = app.page("/guild/7/settings").await.unwrap();
    assert_eq!(bar_flash(&html, "server-settings"), None, "the flash shows once");

    let html = app
        .redirected(
            "/guild/7/ai",
            "guild=7&enabled=true&channel_id=100",
            "/guild/7/ai#ai-settings",
        )
        .await
        .unwrap();
    assert_eq!(bar_flash(&html, "ai-settings"), Some("AI Chat settings saved."));
    let ai = settings.ai.get(7).await.unwrap();
    assert!(ai.enabled);
    assert_eq!(ai.channel_id, Some(100));

    let html = app
        .redirected(
            "/guild/7/family",
            "guild=7&max_partners=4",
            "/guild/7/family#family-settings",
        )
        .await
        .unwrap();
    assert_eq!(settings.family.get(7).await.unwrap().max_partners, 4);
    assert_eq!(bar_flash(&html, "family-settings"), Some("Family settings saved."));
    assert_eq!(
        value(&html, "family-settings-max-partners"),
        Some("4"),
        "the page shows what was stored"
    );

    for sent in ["", "0"] {
        let html = app
            .submit(
                "/guild/7/family",
                &format!("guild=7&max_partners={sent}"),
                StatusCode::UNPROCESSABLE_ENTITY,
            )
            .await
            .unwrap();
        assert_eq!(settings.family.get(7).await.unwrap().max_partners, 4);
        assert_eq!(bar_flash(&html, "family-settings"), None, "{html}");
        assert_eq!(
            field_error(&html, "family-settings-max-partners"),
            Some("enter a whole number of at least 1"),
            "{sent:?}: {html}"
        );
        assert!(html.contains(r#"aria-invalid="true""#), "{html}");
        assert_eq!(value(&html, "family-settings-max-partners"), Some(sent));
    }

    let html = app
        .redirected(
            "/guild/7/honeypot",
            "guild=7&channel_id=100&exempt_admins=true&exempt_role_id=&purge_seconds=999999&points=0",
            "/guild/7/honeypot#honeypot-settings",
        )
        .await
        .unwrap();
    let honeypot = settings.honeypot.get(7).await.unwrap();
    assert_eq!(
        (
            honeypot.channel_id,
            honeypot.exempt_admins,
            honeypot.purge_seconds,
            honeypot.points
        ),
        (Some(100), true, 604_800, 0)
    );
    assert_eq!(value(&html, "honeypot-settings-purge-seconds"), Some("604800"));
    assert_eq!(value(&html, "honeypot-settings-points"), Some("0"));

    let html = app
        .redirected(
            "/guild/7/moderation",
            "guild=7&reset_lifted_bans=true",
            "/guild/7/moderation#moderation-settings",
        )
        .await
        .unwrap();
    assert!(settings.moderation.get(7).await.unwrap().reset_lifted_bans);
    assert_eq!(
        bar_flash(&html, "moderation-settings"),
        Some("Moderation settings saved.")
    );
    assert_eq!(
        selected(&html, "moderation-settings-reset-lifted-bans"),
        Some("true")
    );

    app.redirected(
        "/guild/7/lfg",
        "guild=7&lfg_channel_id=104&lfg_role_id=201&lfg_scheduled_thread_id=300",
        "/guild/7/lfg#lfg-settings",
    )
    .await
    .unwrap();
    let lfg = settings.lfg.get(7).await.unwrap();
    assert_eq!(
        (lfg.lfg_channel_id, lfg.lfg_role_id, lfg.lfg_scheduled_thread_id),
        (Some(104), Some(201), Some(300))
    );

    let html = app
        .redirected(
            "/guild/7/music",
            "guild=7&dj_role_id=200&auto_disconnect_secs=60&announce_now_playing=false&announce_channel_id=101",
            "/guild/7/music#music-settings",
        )
        .await
        .unwrap();
    let music = settings.music.get(7).await.unwrap();
    assert_eq!(
        (music.dj_role_id, music.auto_disconnect_secs, music.announce_now_playing),
        (Some(200), 60, false)
    );
    assert_eq!(
        selected(&html, "music-settings-announce-now-playing"),
        Some("false")
    );

    let html = app
        .redirected(
            "/guild/7/temp-voice",
            "guild=7&temp_voice_category=102&temp_voice_creator_channel=103",
            "/guild/7/temp-voice#temp-voice-settings",
        )
        .await
        .unwrap();
    assert_eq!(
        settings.temp_voice.get(7).await.unwrap().temp_voice_creator_channel,
        Some(103)
    );
    assert_eq!(
        bar_flash(&html, "temp-voice-settings"),
        Some("Temp voice settings saved.")
    );
    assert_eq!(count(&html, "data-flash"), 1, "{html}");
    assert_eq!(app.discord.count("POST", "/guilds/7/channels"), 0);

    app.discord.reply(
        "GET",
        "/guilds/7/channels",
        200,
        &list(&[
            channel_json(100, "rules", 0, 0),
            channel_json(102, "Voice", 4, 2),
            channel_json(103, "lobby", 2, 3),
            channel_json(400, "\u{2795} Creator Channel", 2, 5),
        ]),
    );
    let html = app
        .redirected(
            "/guild/7/temp-voice/create",
            "guild=7&temp_voice_category=102",
            "/guild/7/temp-voice#temp-voice-settings",
        )
        .await
        .unwrap();
    assert_eq!(app.discord.count("POST", "/guilds/7/channels"), 1);
    let temp_voice = settings.temp_voice.get(7).await.unwrap();
    assert_eq!(
        (temp_voice.temp_voice_category, temp_voice.temp_voice_creator_channel),
        (Some(102), Some(400))
    );
    assert_eq!(
        bar_flash(&html, "temp-voice-settings"),
        Some("Creator channel created.")
    );
    assert_eq!(
        selected(&html, "temp-voice-settings-temp-voice-creator-channel"),
        Some("400")
    );

    for path in [
        "/guild/7/temp-voice?created=1",
        "/guild/7/family?saved=1",
        "/guild/7/settings?added=1",
    ] {
        let html = app.page(path).await.unwrap();
        assert_eq!(
            count(&html, "data-flash"),
            0,
            "legacy flags are ignored: {path}"
        );
    }
    assert_eq!(app.discord.count("POST", "/guilds/7/channels"), 1);

    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn temp_voice_keeps_the_roles_that_can_make_channels_persistent(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    let temp_voice = &app.app.settings.temp_voice;
    let page = "/guild/7/temp-voice";
    let add = "/guild/7/temp-voice/add-persistent-role";
    let remove = "/guild/7/temp-voice/remove-persistent-role";
    let done = "/guild/7/temp-voice#persistent-roles";

    let html = app.page(page).await.unwrap();
    assert!(html.contains("Only staff can make channels persistent."), "{html}");

    let html = app.redirected(add, "guild=7&role_id=200", done).await.unwrap();
    assert!(html.contains("Role added."), "{html}");
    assert!(!html.contains("Only staff can make channels persistent."), "{html}");
    assert!(
        !element(&html, "select", "add-persistent-role-role-id")
            .unwrap()
            .contains(r#"value="200""#),
        "an allowed role is not offered again"
    );
    assert_eq!(duplicate_ids(&html), Vec::<String>::new());

    for (body, error) in [
        ("guild=7&role_id=200", "that role can already make channels persistent"),
        ("guild=7&role_id=7", "invalid role"),
        ("guild=7&role_id=", "invalid role"),
    ] {
        let html =
            app.submit(add, body, StatusCode::UNPROCESSABLE_ENTITY).await.unwrap();
        assert_eq!(field_error(&html, "add-persistent-role-role-id"), Some(error));
    }
    for body in ["guild=7&role_id=999", "guild=8&role_id=201"] {
        app.submit(add, body, StatusCode::UNPROCESSABLE_ENTITY).await.unwrap();
    }
    assert_eq!(temp_voice.get(7).await.unwrap().persistent_role_ids, [200]);

    app.redirected(add, "guild=7&role_id=201", done).await.unwrap();
    app.redirected(
        page,
        "guild=7&temp_voice_category=102&temp_voice_creator_channel=103",
        "/guild/7/temp-voice#temp-voice-settings",
    )
    .await
    .unwrap();
    assert_eq!(
        temp_voice.get(7).await.unwrap().persistent_role_ids,
        [200, 201],
        "saving the channels keeps the roles"
    );

    app.redirected(remove, "guild=7&role_id=200", done).await.unwrap();
    assert_eq!(temp_voice.get(7).await.unwrap().persistent_role_ids, [201]);
    let html = app
        .submit(remove, "guild=7&role_id=200", StatusCode::UNPROCESSABLE_ENTITY)
        .await
        .unwrap();
    assert_eq!(
        summary(&html, "remove-persistent-role"),
        Some("Not removed: that role can't make channels persistent")
    );

    temp_voice
        .update_unlogged(7, |row| row.persistent_role_ids = (300..310).collect())
        .await
        .unwrap();
    let html = app.page(page).await.unwrap();
    assert!(html.contains("All 10 role slots are in use."), "{html}");
    let html = app
        .submit(add, "guild=7&role_id=200", StatusCode::UNPROCESSABLE_ENTITY)
        .await
        .unwrap();
    assert!(html.contains("@unknown (300)"), "a deleted role can be removed");
    assert_eq!(temp_voice.get(7).await.unwrap().persistent_role_ids.len(), 10);

    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_marketplace_keeps_its_tags_and_its_log_channel(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    let forum = r#"{"id":"104","type":15,"name":"market","position":1,"guild_id":"7","available_tags":[{"id":"600","name":"Selling","moderated":false,"emoji_id":null,"emoji_name":null}]}"#;
    let other = forum.replace("104", "105").replace("600", "700");
    let channels = list(&[channel_json(100, "log", 0, 0), forum.to_owned(), other]);
    app.discord.reply("GET", "/guilds/7/channels", 200, &channels);
    serve_bot(&app.discord);
    let settings = &app.app.settings.market;
    settings.update_unlogged(7, |p| p.trader_role_id = Some(201)).await.unwrap();
    let filled = |forum: u64, role: u64, log: &str, sell: &str| {
        let tags = MARKET_TAGS.map(|tag| {
            let id = if tag.key == "sell" { sell } else { "" };
            format!("&{}={id}", tag.field)
        });
        format!(
            "guild=7&forum_id={forum}&trader_role_id={role}&log_channel_id={log}&report_channel_id=&report_role_id=&min_member_days=999&daily_posts=0&trial_mode=false{}",
            tags.concat()
        )
    };
    let body = |role, log, sell| filled(104, role, log, sell);
    let path = "/guild/7/marketplace";
    let done = "/guild/7/marketplace#marketplace-settings";

    let html = app.redirected(path, &body(201, "100", "600"), done).await.unwrap();

    assert_eq!(
        bar_flash(&html, "marketplace-settings"),
        Some("Marketplace settings saved.")
    );
    let saved = settings.get(7).await.unwrap();
    assert_eq!((saved.forum_id, saved.trader_role_id), (Some(104), Some(201)));
    assert_eq!((saved.min_member_days, saved.daily_posts), (365, 1));
    assert!(!saved.trial_mode);
    assert_eq!(*saved.tags, BTreeMap::from([("sell".to_owned(), 600)]));
    assert_eq!(selected(&html, "marketplace-settings-tag-sell"), Some("600"));
    assert_eq!(selected(&html, "marketplace-settings-log-channel-id"), Some("100"));

    let log_choice =
        async || Channels::load(&pool, 7).await.unwrap().choice(Source::Marketplace);
    assert_eq!(log_choice().await, Choice::Channel(100));

    let html = app.redirected(path, &body(201, "off", ""), done).await.unwrap();
    assert_eq!(selected(&html, "marketplace-settings-log-channel-id"), Some("off"));
    assert_eq!(log_choice().await, Choice::Off);

    let html = app.redirected(path, &body(201, "", ""), done).await.unwrap();
    assert_eq!(selected(&html, "marketplace-settings-log-channel-id"), Some(""));
    assert_eq!(log_choice().await, Choice::Follow);
    assert_eq!(*settings.get(7).await.unwrap().tags, BTreeMap::new());

    let refused = StatusCode::UNPROCESSABLE_ENTITY;
    for tag in ["601", "700"] {
        let html = app.submit(path, &body(201, "", tag), refused).await.unwrap();
        assert_eq!(
            field_error(&html, "marketplace-settings-tag-sell"),
            Some("that tag isn't in the forum you picked")
        );
    }
    app.submit(path, &filled(100, 201, "", ""), refused).await.unwrap();
    assert_eq!(settings.get(7).await.unwrap().forum_id, Some(104));

    // The saved tag of the old forum is still in the form.
    app.redirected(path, &body(201, "", "600"), done).await.unwrap();
    app.redirected(path, &filled(105, 201, "", "600"), done).await.unwrap();
    let saved = settings.get(7).await.unwrap();
    assert_eq!(saved.forum_id, Some(105));
    assert_eq!(*saved.tags, BTreeMap::new());

    // The member manages the server but not its roles.
    let html = app.submit(path, &body(200, "", ""), refused).await.unwrap();
    assert_eq!(
        field_error(&html, "marketplace-settings-trader-role-id"),
        Some("You need the Manage Roles permission to set up roles.")
    );
    assert_eq!(settings.get(7).await.unwrap().trader_role_id, Some(201));
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_marketplace_reports_can_have_their_own_channel_and_role(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    serve_bot(&app.discord);
    let settings = &app.app.settings.market;
    let body = |log: &str, reports: &str, role: &str| {
        let tags = MARKET_TAGS.map(|tag| format!("&{}=", tag.field));
        format!(
            "guild=7&forum_id=&trader_role_id=&log_channel_id={log}&report_channel_id={reports}&report_role_id={role}&min_member_days=30&daily_posts=3&trial_mode=true{}",
            tags.concat()
        )
    };
    let stored = async || {
        let reports = Source::MarketplaceReports;
        let channels = Channels::load(&pool, 7).await.unwrap();
        (
            channels.channel(Source::Marketplace),
            channels.choice(reports),
            channels.channel(reports),
            settings.get(7).await.unwrap().report_role_id,
        )
    };
    let shown = |html: &str| {
        ["log-channel-id", "report-channel-id", "report-role-id"].map(|field| {
            selected(html, &format!("marketplace-settings-{field}"))
                .map(str::to_owned)
        })
    };
    let path = "/guild/7/marketplace";
    let done = "/guild/7/marketplace#marketplace-settings";

    // The member could not hand out role 200, and mentioning it needs no such right.
    let html = app.redirected(path, &body("100", "101", "200"), done).await.unwrap();
    let own = Choice::Channel(101);
    assert_eq!(stored().await, (Some(100), own, Some(101), Some(200)));
    assert_eq!(shown(&html), ["100", "101", "200"].map(|id| Some(id.to_owned())));

    let html = app.redirected(path, &body("100", "", "200"), done).await.unwrap();
    assert_eq!(stored().await, (Some(100), Choice::Follow, Some(100), Some(200)));
    assert_eq!(shown(&html), ["100", "", "200"].map(|id| Some(id.to_owned())));

    let html = app.redirected(path, &body("", "101", ""), done).await.unwrap();
    assert_eq!(stored().await, (None, own, Some(101), None));
    assert_eq!(shown(&html), ["", "101", ""].map(|id| Some(id.to_owned())));

    for (body, reason) in [
        (body("100", "999", "200"), "Not saved: that channel is not in this server"),
        (body("100", "100", "999"), "Not saved: that role is not in this server"),
    ] {
        let html =
            app.submit(path, &body, StatusCode::UNPROCESSABLE_ENTITY).await.unwrap();
        assert_eq!(summary(&html, "marketplace-settings"), Some(reason));
        assert_eq!(stored().await, (None, own, Some(101), None));
    }
    for (body, field, reason) in [
        (
            body("100", "off", ""),
            "report-channel-id",
            "invalid value for `report_channel_id`",
        ),
        (
            body("103", "101", ""),
            "log-channel-id",
            "pick a text or announcement channel",
        ),
    ] {
        let html =
            app.submit(path, &body, StatusCode::UNPROCESSABLE_ENTITY).await.unwrap();
        assert_eq!(
            field_error(&html, &format!("marketplace-settings-{field}")),
            Some(reason)
        );
        assert_eq!(stored().await, (None, own, Some(101), None));
    }
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_marketplace_shows_what_it_takes_from_the_main_log(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    register_bot(&pool).await.unwrap();
    choose(&pool, 7, &[(Source::All, Choice::Channel(100))]).await.unwrap();
    let stored = choices(&pool, 7).await.unwrap();
    let shows_inherited = |html: &str| {
        for (field, text) in [
            ("log-channel-id", "Same as the main log"),
            ("report-channel-id", "Same as the marketplace log"),
        ] {
            let id = format!("marketplace-settings-{field}");
            assert_eq!(selected(html, &id), Some(""));
            assert!(
                element(html, "select", &id)
                    .unwrap()
                    .contains(&format!(r#"<option value="" selected="">{text}<"#)),
                "{html}"
            );
        }
    };

    shows_inherited(&app.page("/guild/7/marketplace").await.unwrap());

    let tags: String = MARKET_TAGS.map(|tag| format!("&{}=", tag.field)).concat();
    let body = format!(
        "guild=7&forum_id=&trader_role_id=&log_channel_id=&report_channel_id=&report_role_id=&min_member_days=30&daily_posts=3&trial_mode=true{tags}"
    );
    let html = app
        .redirected(
            "/guild/7/marketplace",
            &body,
            "/guild/7/marketplace#marketplace-settings",
        )
        .await
        .unwrap();

    shows_inherited(&html);
    assert_eq!(choices(&pool, 7).await.unwrap(), stored, "no marketplace row");
    assert_eq!(queued_logs(&pool).await.unwrap(), []);
    assert_eq!(app.discord.count("GET", "/users/@me"), 0);
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_logs_page_shows_each_stored_choice(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    serve_bot(&app.discord);
    choose(&pool, 7, &[
        (Source::All, Choice::Channel(100)),
        (Source::Honeypot, Choice::Off),
        (Source::Marketplace, Choice::Channel(101)),
    ])
    .await
    .unwrap();

    let html = app.page("/guild/7/logs").await.unwrap();

    assert!(html.contains(&title("Logs")), "{html}");
    let main = main_content(&html);
    assert!(!main.contains("lamp"), "logs has no module: {main}");
    assert!(
        main.contains(
            "When someone changes a channel here, Zayden says so in the old channel and in the new one."
        ),
        "{main}"
    );
    for (field, label, value, empty, off) in [
        ("all", "Main log", "100", "Off", false),
        ("infractions", "Infractions", "", "Same as the main log", true),
        ("honeypot", "Honeypot", "off", "Same as the main log", true),
        ("role-grants", "Roles", "", "Same as the main log", true),
        ("tickets", "Tickets", "", "Same as the main log", true),
        ("settings", "Settings", "", "Same as the main log", true),
        ("marketplace", "Marketplace", "101", "Same as the main log", true),
        (
            "marketplace-reports",
            "Marketplace reports",
            "",
            "Same as the marketplace log",
            false,
        ),
        ("server", "Server", "", "Same as the main log", true),
        ("members", "Members", "", "Same as the main log", true),
        ("joins", "Joins", "", "Off", false),
        ("voice", "Voice", "", "Off", false),
        ("messages", "Messages", "", "Off", false),
    ] {
        let id = format!("logs-settings-{field}");
        assert_eq!(selected(main, &id), Some(value), "{field}");
        assert!(main.contains(&format!(r#"for="{id}">{label}</label>"#)), "{main}");
        let select = element(main, "select", &id).unwrap();
        assert!(select.contains(&format!(">{empty}</option>")), "{select}");
        assert_eq!(select.contains(r#"value="off""#), off, "{select}");
        assert!(select.contains(r#"value="101""#), "{select}");
        assert!(!select.contains(r#"value="103""#), "no voice channel: {select}");
    }
    assert!(!main.contains("warning"), "{main}");
    let test = element(main, "form", "logs-test").unwrap();
    assert!(test.contains(r#"action="/guild/7/logs/test""#), "{test}");
    assert!(test.contains(">Send a test entry</button>"), "{test}");
    assert_eq!(duplicate_ids(&html), Vec::<String>::new());
    assert!(
        main.contains(
            r#"messages sent or edited from then on. <a href="/upgrade">See plans</a></p>"#
        ),
        "{main}"
    );
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn saving_the_logs_stores_every_pick_and_tells_both_channels(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    serve_bot(&app.discord);
    register_bot(&pool).await.unwrap();
    choose(&pool, 7, &[(Source::All, Choice::Channel(100))]).await.unwrap();
    let path = "/guild/7/logs";
    let done = "/guild/7/logs#logs-settings";
    let body = logs_body([
        "101", "100", "off", "", "", "", "100", "101", "", "", "", "", "",
    ]);

    let html = app.redirected(path, &body, done).await.unwrap();

    assert_eq!(bar_flash(&html, "logs-settings"), Some("Log settings saved."));
    assert_eq!(choices(&pool, 7).await.unwrap(), [
        Choice::Channel(101),
        Choice::Channel(100),
        Choice::Off,
        Choice::Follow,
        Choice::Follow,
        Choice::Follow,
        Choice::Channel(100),
        Choice::Channel(101),
        Choice::Follow,
        Choice::Follow,
        Choice::Follow,
        Choice::Follow,
        Choice::Follow,
    ]);
    let entries = queued_logs(&pool).await.unwrap();
    let [(100, old), (101, new)] = entries.as_slice() else {
        panic!("one entry each for the old and the new channel: {entries:?}");
    };
    for line in [
        "**Main log:** <#100> → <#101>",
        "**Infractions:** same as main log → <#100>",
        "**Honeypot:** same as main log → off",
    ] {
        assert!(old.contains(line), "{line}: {old}");
    }
    assert!(new.contains("**Main log:** <#100> → <#101>"), "{new}");
    assert!(!new.contains("Honeypot"), "{new}");

    app.redirected(path, &body, done).await.unwrap();
    assert_eq!(queued_logs(&pool).await.unwrap(), [], "nothing changed");
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_junk_log_choice_is_refused_at_its_field(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    serve_bot(&app.discord);
    register_bot(&pool).await.unwrap();
    choose(&pool, 7, &[(Source::Infractions, Choice::Off)]).await.unwrap();
    let stored = choices(&pool, 7).await.unwrap();

    for (picks, field, name) in [
        (
            ["100", "abc", "", "", "", "", "", "", "", "", "", "", ""],
            "infractions",
            "infractions",
        ),
        (["off", "off", "", "", "", "", "", "", "", "", "", "", ""], "all", "all"),
        (
            ["", "off", "", "", "", "", "", "off", "", "", "", "", ""],
            "marketplace-reports",
            "marketplace_reports",
        ),
        (["", "", "", "", "", "", "", "", "", "", "off", "", ""], "joins", "joins"),
        (["", "", "", "", "", "", "", "", "", "", "", "off", ""], "voice", "voice"),
        (
            ["", "", "", "", "", "", "", "", "", "", "", "", "off"],
            "messages",
            "messages",
        ),
    ] {
        let html = app
            .submit(
                "/guild/7/logs",
                &logs_body(picks),
                StatusCode::UNPROCESSABLE_ENTITY,
            )
            .await
            .unwrap();
        assert_eq!(
            field_error(&html, &format!("logs-settings-{field}")),
            Some(format!("invalid value for `{name}`").as_str()),
            "{picks:?}: {html}"
        );
        assert_eq!(choices(&pool, 7).await.unwrap(), stored);
    }
    assert_eq!(queued_logs(&pool).await.unwrap(), []);
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn saving_the_logs_without_a_channel_list_changes_nothing(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    register_bot(&pool).await.unwrap();
    choose(&pool, 7, &[
        (Source::All, Choice::Channel(100)),
        (Source::Infractions, Choice::Off),
        (Source::Marketplace, Choice::Channel(101)),
    ])
    .await
    .unwrap();
    let stored = choices(&pool, 7).await.unwrap();
    let down = r#"{"message":"boom","code":0}"#;
    app.discord.reply("GET", "/guilds/7/channels", 500, down);
    let picks = ["100", "off", "", "", "", "", "101", "", "", "", "", "", ""];

    let html = app.page("/guild/7/logs").await.unwrap();
    let names = [
        "all",
        "infractions",
        "honeypot",
        "role_grants",
        "tickets",
        "settings",
        "marketplace",
        "marketplace_reports",
        "server",
        "members",
        "joins",
        "voice",
        "messages",
    ];
    for (name, value) in names.into_iter().zip(picks) {
        let kept = format!(r#"<input type="hidden" name="{name}" value="{value}">"#);
        assert!(html.contains(&kept), "{kept}: {html}");
    }

    let done = "/guild/7/logs#logs-settings";
    app.redirected("/guild/7/logs", &logs_body(picks), done).await.unwrap();
    assert_eq!(choices(&pool, 7).await.unwrap(), stored);
    assert_eq!(queued_logs(&pool).await.unwrap(), []);
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_new_log_channel_has_to_take_the_bots_posts(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    serve_bot(&app.discord);
    let channels = list(&[
        overwritten_json(
            100,
            "rules",
            200,
            Permissions::empty(),
            Permissions::EMBED_LINKS,
        ),
        channel_json(101, "news", 5, 1),
        channel_json(103, "lobby", 2, 3),
    ]);
    app.discord.reply("GET", "/guilds/7/channels", 200, &channels);
    let refused = StatusCode::UNPROCESSABLE_ENTITY;

    for (picks, field, reason) in [
        (
            ["101", "100", "", "", "", "", "", "", "", "", "", "", ""],
            "infractions",
            "Zayden can't post there. It needs View Channel, Send Messages and Embed Links in that channel.",
        ),
        (
            ["101", "", "103", "", "", "", "", "", "", "", "", "", ""],
            "honeypot",
            "pick a text or announcement channel",
        ),
    ] {
        let html =
            app.submit("/guild/7/logs", &logs_body(picks), refused).await.unwrap();
        let id = format!("logs-settings-{field}");
        assert_eq!(field_error(&html, &id), Some(reason), "{picks:?}: {html}");
    }
    let body = logs_body(["101", "", "", "", "", "", "999", "", "", "", "", "", ""]);
    let html = app.submit("/guild/7/logs", &body, refused).await.unwrap();
    assert_eq!(
        summary(&html, "logs-settings"),
        Some("Not saved: that channel is not in this server")
    );
    assert_eq!(choices(&pool, 7).await.unwrap(), [Choice::Follow; 13]);

    choose(&pool, 7, &[
        (Source::Infractions, Choice::Channel(100)),
        (Source::Honeypot, Choice::Channel(103)),
        (Source::Marketplace, Choice::Channel(999)),
    ])
    .await
    .unwrap();
    app.redirected(
        "/guild/7/logs",
        &logs_body(["101", "100", "103", "", "", "", "999", "", "", "", "", "", ""]),
        "/guild/7/logs#logs-settings",
    )
    .await
    .unwrap();
    assert_eq!(choices(&pool, 7).await.unwrap(), [
        Choice::Channel(101),
        Choice::Channel(100),
        Choice::Channel(103),
        Choice::Follow,
        Choice::Follow,
        Choice::Follow,
        Choice::Channel(999),
        Choice::Follow,
        Choice::Follow,
        Choice::Follow,
        Choice::Follow,
        Choice::Follow,
        Choice::Follow,
    ]);
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_logs_page_warns_about_the_channels_in_use(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    let channels = list(&[
        overwritten_json(
            100,
            "rules",
            7,
            Permissions::VIEW_CHANNEL,
            Permissions::empty(),
        ),
        overwritten_json(
            101,
            "news",
            200,
            Permissions::empty(),
            Permissions::SEND_MESSAGES,
        ),
        channel_json(103, "lobby", 2, 3),
    ]);
    app.discord.reply("GET", "/guilds/7/channels", 200, &channels);
    choose(&pool, 7, &[
        (Source::All, Choice::Channel(100)),
        (Source::Infractions, Choice::Channel(999)),
        (Source::Honeypot, Choice::Channel(101)),
        (Source::MarketplaceReports, Choice::Channel(103)),
    ])
    .await
    .unwrap();

    let html = app.page("/guild/7/logs").await.unwrap();
    assert!(
        !html.contains("warning"),
        "no warnings without a bot to check with: {html}"
    );

    serve_bot(&app.discord);
    let html = app.page("/guild/7/logs").await.unwrap();
    let main = main_content(&html);
    for warning in [
        "#rules: Everyone in the server can read this log.",
        "999: This channel was deleted, so nothing is logged there.",
        "#news: Zayden can't post there. It needs View Channel, Send Messages and Embed Links.",
        "#lobby: Zayden can't log in this kind of channel.",
    ] {
        assert_eq!(count(main, warning), 1, "{warning}: {main}");
    }
    assert_eq!(count(main, r#" warning""#), 4, "{main}");
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_logs_page_warns_when_it_cannot_read_the_audit_log(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    serve_bot(&app.discord);
    let warning = "Zayden can't see what staff do in Discord. The server and members logs stay empty, the voice log misses staff who move or disconnect someone, and the messages log doesn't say when staff delete or pin something. It needs the View Audit Log permission.";
    let warnings = async || {
        let html = app.page("/guild/7/logs").await.unwrap();
        let main = main_content(&html);
        (count(main, warning), count(main, r#" warning""#))
    };
    serve_roles(&app.discord, CAN_LOG);

    choose(&pool, 7, &[(Source::Members, Choice::Channel(100))]).await.unwrap();
    assert_eq!(warnings().await, (1, 1), "only the members log has a channel");

    choose(&pool, 7, &[
        (Source::All, Choice::Channel(100)),
        (Source::Members, Choice::Follow),
    ])
    .await
    .unwrap();
    assert_eq!(warnings().await, (1, 1), "both follow the main log");

    choose(&pool, 7, &[
        (Source::Server, Choice::Off),
        (Source::Members, Choice::Off),
    ])
    .await
    .unwrap();
    assert_eq!(warnings().await, (0, 0), "both logs are off");

    choose(&pool, 7, &[(Source::Voice, Choice::Channel(100))]).await.unwrap();
    assert_eq!(warnings().await, (1, 1), "the voice log is on");

    choose(&pool, 7, &[
        (Source::Voice, Choice::Follow),
        (Source::Messages, Choice::Channel(100)),
    ])
    .await
    .unwrap();
    assert_eq!(warnings().await, (1, 1), "the messages log is on");

    choose(&pool, 7, &[
        (Source::Messages, Choice::Follow),
        (Source::Server, Choice::Follow),
    ])
    .await
    .unwrap();
    assert_eq!(warnings().await, (1, 1), "the server log is on");

    for mods in [CAN_LOG | Permissions::VIEW_AUDIT_LOG, Permissions::ADMINISTRATOR] {
        serve_roles(&app.discord, mods);
        assert_eq!(warnings().await, (0, 0), "{mods:?}");
    }
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn leaving_out_other_bots_is_saved_and_logged(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    serve_bot(&app.discord);
    register_bot(&pool).await.unwrap();
    choose(&pool, 7, &[(Source::All, Choice::Channel(100))]).await.unwrap();
    let logging = &app.app.settings.logging;
    let toggle = "logs-settings-skip-bots";
    let path = "/guild/7/logs";
    let done = "/guild/7/logs#logs-settings";
    let logged = logs_body(["100", "", "", "", "", "", "", "", "", "", "", "", ""]);
    let left_out = logged.replace("skip_bots=false", "skip_bots=true");

    let html = app.page(path).await.unwrap();
    assert_eq!(selected(&html, toggle), Some("false"));

    let html = app.redirected(path, &left_out, done).await.unwrap();

    assert!(logging.get(7).await.unwrap().skip_bots);
    assert_eq!(selected(&html, toggle), Some("true"));
    let entries = queued_logs(&pool).await.unwrap();
    let [(100, entry)] = entries.as_slice() else {
        panic!("one entry: {entries:?}");
    };
    for line in
        ["**Settings:** Logs", "**Actions by other bots:** logged → left out"]
    {
        assert!(entry.contains(line), "{line}: {entry}");
    }

    let html = app.redirected(path, &logged, done).await.unwrap();

    assert!(!logging.get(7).await.unwrap().skip_bots);
    assert_eq!(selected(&html, toggle), Some("false"));
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_joins_voice_and_messages_logs_never_take_the_main_channel(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    serve_bot(&app.discord);
    choose(&pool, 7, &[(Source::All, Choice::Channel(100))]).await.unwrap();
    let path = "/guild/7/logs";
    let done = "/guild/7/logs#logs-settings";
    let stored = async || {
        let channels = Channels::load(&pool, 7).await.unwrap();
        [Source::Joins, Source::Voice, Source::Messages]
            .map(|source| (channels.choice(source), channels.channel(source)))
    };
    let shows_off = |html: &str| {
        for id in
            ["logs-settings-joins", "logs-settings-voice", "logs-settings-messages"]
        {
            assert_eq!(selected(html, id), Some(""), "{id}");
            assert!(
                element(html, "select", id)
                    .unwrap()
                    .contains(r#"<option value="" selected="">Off<"#),
                "{html}"
            );
        }
    };

    shows_off(&app.page(path).await.unwrap());
    assert_eq!(stored().await, [(Choice::Follow, None); 3]);

    let picked =
        logs_body(["100", "", "", "", "", "", "", "", "", "", "101", "100", "101"]);
    let html = app.redirected(path, &picked, done).await.unwrap();
    assert_eq!(stored().await, [
        (Choice::Channel(101), Some(101)),
        (Choice::Channel(100), Some(100)),
        (Choice::Channel(101), Some(101)),
    ]);
    assert_eq!(selected(&html, "logs-settings-joins"), Some("101"));
    assert_eq!(selected(&html, "logs-settings-voice"), Some("100"));
    assert_eq!(selected(&html, "logs-settings-messages"), Some("101"));

    let cleared = logs_body(["100", "", "", "", "", "", "", "", "", "", "", "", ""]);
    let html = app.redirected(path, &cleared, done).await.unwrap();
    assert_eq!(stored().await, [(Choice::Follow, None); 3]);
    shows_off(&html);
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_age_that_marks_an_account_as_new_is_checked_before_saving(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    serve_bot(&app.discord);
    let logging = &app.app.settings.logging;
    let field = "logs-settings-young-account-days";
    let path = "/guild/7/logs";
    let done = "/guild/7/logs#logs-settings";
    let body = |main: &str, days: &str| {
        logs_body([main, "", "", "", "", "", "", "", "", "", "", "", ""])
            .replace("young_account_days=7", &format!("young_account_days={days}"))
    };

    let html = app.page(path).await.unwrap();
    assert_eq!(value(&html, field), Some("7"));
    assert!(canonical(&html).contains(r#"max="365" min="0""#), "{html}");

    for days in ["0", "365"] {
        let html = app.redirected(path, &body("100", days), done).await.unwrap();
        let saved = logging.get(7).await.unwrap().young_account_days;
        assert_eq!(saved.to_string(), days);
        assert_eq!(value(&html, field), Some(days));
    }

    let stored = choices(&pool, 7).await.unwrap();
    for days in ["-1", "366", "x", ""] {
        let sent = body("101", days).replace("skip_bots=false", "skip_bots=true");
        let html =
            app.submit(path, &sent, StatusCode::UNPROCESSABLE_ENTITY).await.unwrap();
        assert_eq!(
            field_error(&html, field),
            Some("invalid value for `young_account_days`"),
            "{days:?}: {html}"
        );
        assert_eq!(value(&html, field), Some(days));
        let row = logging.get(7).await.unwrap();
        assert_eq!((row.young_account_days, row.skip_bots), (365, false));
        assert_eq!(choices(&pool, 7).await.unwrap(), stored);
    }
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_voice_and_messages_logs_keep_what_they_leave_out(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    app.discord.reply(
        "GET",
        "/guilds/7/members/900",
        200,
        r#"{"communication_disabled_until":null,"deaf":false,"flags":0,"joined_at":null,"mute":false,"nick":"Quiet One","roles":[],"user":{"accent_color":null,"avatar":null,"avatar_decoration":null,"avatar_decoration_data":null,"banner":null,"discriminator":"0","id":"900","username":"quiet"}}"#,
    );
    register_bot(&pool).await.unwrap();
    choose(&pool, 7, &[(Source::Voice, Choice::Channel(100))]).await.unwrap();
    let logging = &app.app.settings.logging;
    let kept = async || {
        let row = logging.get(7).await.unwrap();
        (
            row.ignored_channel_ids.clone(),
            row.ignored_role_ids.clone(),
            row.ignored_user_ids.clone(),
        )
    };
    let page = "/guild/7/logs";
    let add = "/guild/7/logs/ignore";
    let remove = "/guild/7/logs/stop-ignoring";
    let done = "/guild/7/logs#logs-ignored";
    let refused = StatusCode::UNPROCESSABLE_ENTITY;

    let html = app.page(page).await.unwrap();
    assert!(html.contains("Nothing is left out."), "{html}");
    let channels = element(&html, "select", "ignore-channel-id").unwrap();
    for id in ["100", "101", "102", "103", "104"] {
        let option = format!(r#"value="{id}""#);
        assert!(channels.contains(&option), "{id}: {channels}");
    }

    let html =
        app.redirected(add, "guild=7&kind=channel&id=103", done).await.unwrap();
    assert!(html.contains("Left out of the voice and messages logs."), "{html}");
    assert!(!html.contains("Nothing is left out."), "{html}");
    let entries = queued_logs(&pool).await.unwrap();
    let [(100, entry)] = entries.as_slice() else {
        panic!("one entry: {entries:?}");
    };
    for line in ["**Channels left out of the voice and messages logs:**", "<#103>"] {
        assert!(entry.contains(line), "{line}: {entry}");
    }
    app.redirected(add, "guild=7&kind=channel&id=102", done).await.unwrap();
    app.redirected(add, "guild=7&kind=role&id=200", done).await.unwrap();
    app.redirected(add, "guild=7&kind=channel&id=100", done).await.unwrap();
    app.redirected(add, "guild=7&kind=channel&id=104", done).await.unwrap();
    let html =
        app.redirected(add, "guild=7&kind=member&id=+900+", done).await.unwrap();
    assert_eq!(kept().await, (vec![103, 102, 100, 104], vec![200], vec![900]));
    for name in
        ["#lobby", "Voice (category)", "#rules", "#help", "@Mods", "Quiet One"]
    {
        assert!(html.contains(&format!("Remove {name}")), "{name}: {html}");
    }
    for (field, id) in [
        ("ignore-channel-id", "100"),
        ("ignore-channel-id", "103"),
        ("ignore-channel-id", "104"),
        ("ignore-role-id", "200"),
    ] {
        let select = element(&html, "select", field).unwrap();
        assert!(!select.contains(&format!(r#"value="{id}""#)), "{select}");
    }
    assert_eq!(duplicate_ids(&html), Vec::<String>::new());
    queued_logs(&pool).await.unwrap();

    for (kind, id, error) in [
        ("channel", "103", "that is already left out"),
        ("role", "200", "that is already left out"),
        ("member", "900", "that is already left out"),
        ("role", "7", "pick one, or enter a valid ID"),
        ("channel", "", "pick one, or enter a valid ID"),
        ("role", "-5", "pick one, or enter a valid ID"),
        ("member", "abc", "pick one, or enter a valid ID"),
    ] {
        let body = format!("guild=7&kind={kind}&id={id}");
        let html = app.submit(add, &body, refused).await.unwrap();
        let field = format!("ignore-{kind}-id");
        assert_eq!(field_error(&html, &field), Some(error), "{body}: {html}");
        assert_eq!(
            summary(&html, &format!("ignore-{kind}")),
            Some(format!("Not added: {error}").as_str()),
            "{body}"
        );
    }
    for body in [
        "guild=7&kind=channel&id=999",
        "guild=7&kind=channel&id=301",
        "guild=7&kind=role&id=999",
        "guild=8&kind=member&id=901",
        "guild=7&kind=server&id=901",
    ] {
        app.submit(add, body, refused).await.unwrap();
    }
    assert_eq!(kept().await, (vec![103, 102, 100, 104], vec![200], vec![900]));
    assert_eq!(queued_logs(&pool).await.unwrap(), []);

    let cleared = logs_body(["", "", "", "", "", "", "", "", "", "", "", "100", ""]);
    app.redirected(page, &cleared, "/guild/7/logs#logs-settings").await.unwrap();
    assert_eq!(
        kept().await,
        (vec![103, 102, 100, 104], vec![200], vec![900]),
        "saving the form keeps the lists"
    );

    let html =
        app.redirected(remove, "guild=7&kind=channel&id=103", done).await.unwrap();
    assert!(html.contains("Logged again."), "{html}");
    assert_eq!(kept().await, (vec![102, 100, 104], vec![200], vec![900]));
    let entries = queued_logs(&pool).await.unwrap();
    assert_eq!(entries.len(), 1, "{entries:?}");
    let html =
        app.submit(remove, "guild=7&kind=channel&id=103", refused).await.unwrap();
    assert_eq!(
        summary(&html, "stop-ignoring"),
        Some("Not removed: that isn't left out")
    );

    logging
        .update_unlogged(7, |row| {
            row.ignored_channel_ids = (300..325).collect();
            row.ignored_role_ids = (400..425).collect();
            row.ignored_user_ids = (500..525).collect();
        })
        .await
        .unwrap();
    let html = app.page(page).await.unwrap();
    for (kind, id) in [("channel", "103"), ("role", "201"), ("member", "900")] {
        let full =
            format!("All 25 {kind} slots are in use. Remove one to add another.");
        assert!(html.contains(&full), "{kind}: {html}");
        assert!(element(&html, "form", &format!("ignore-{kind}")).is_none());
        let body = format!("guild=7&kind={kind}&id={id}");
        app.submit(add, &body, refused).await.unwrap();
    }
    assert!(html.contains("Remove unknown (300)"), "{html}");
    assert!(html.contains("Remove unknown (400)"), "{html}");
    assert!(html.contains("Remove unknown (500)"), "{html}");
    assert_eq!(duplicate_ids(&html), Vec::<String>::new());
    let (channels, roles, members) = kept().await;
    assert_eq!((channels.len(), roles.len(), members.len()), (25, 25, 25));

    app.redirected(remove, "guild=7&kind=channel&id=300", done).await.unwrap();
    assert_eq!(kept().await.0.len(), 24, "a deleted channel can be removed");
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_test_entry_goes_to_every_channel_in_use(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    serve_bot(&app.discord);
    register_bot(&pool).await.unwrap();
    let path = "/guild/7/logs/test";

    let html =
        app.submit(path, "guild=7", StatusCode::UNPROCESSABLE_ENTITY).await.unwrap();
    assert_eq!(summary(&html, "logs-test"), Some("Not sent: Pick a channel first."));
    assert_eq!(queued_logs(&pool).await.unwrap(), []);

    choose(&pool, 7, &[
        (Source::All, Choice::Channel(100)),
        (Source::MarketplaceReports, Choice::Channel(101)),
    ])
    .await
    .unwrap();
    let html =
        app.redirected(path, "guild=7", "/guild/7/logs#logs-test").await.unwrap();
    assert!(
        element(&html, "form", "logs-test")
            .unwrap()
            .contains("Test entries are on their way."),
        "{html}"
    );
    let entries = queued_logs(&pool).await.unwrap();
    let [(100, main), (101, reports)] = entries.as_slice() else {
        panic!("one entry per channel: {entries:?}");
    };
    let followers = "Infractions, Honeypot, Roles, Tickets, Settings, Marketplace, Server, Members";
    assert!(main.contains(followers), "{main}");
    assert!(reports.contains("Marketplace reports"), "{reports}");
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_a_server_manager_changes_or_tests_the_logs(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    serve_bot(&app.discord);
    register_bot(&pool).await.unwrap();
    choose(&pool, 8, &[(Source::All, Choice::Channel(100))]).await.unwrap();
    let stored = choices(&pool, 8).await.unwrap();
    app.app
        .settings
        .logging
        .update_unlogged(8, |row| row.ignored_user_ids = vec![6])
        .await
        .unwrap();
    let save = "guild=8&all=&infractions=&honeypot=&role_grants=&tickets=&settings=&marketplace=&marketplace_reports=&server=&members=&joins=&voice=&messages=&skip_bots=false&young_account_days=7";

    for (path, body) in [
        ("/guild/8/logs", save),
        ("/guild/8/logs/test", "guild=8"),
        ("/guild/8/logs/ignore", "guild=8&kind=member&id=5"),
        ("/guild/8/logs/stop-ignoring", "guild=8&kind=member&id=6"),
    ] {
        let html =
            app.submit(path, body, StatusCode::UNPROCESSABLE_ENTITY).await.unwrap();
        assert_eq!(summary(&html, "page"), Some("Not saved: forbidden"), "{path}");

        let response = app.post(path, body, None).await.unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
        assert_eq!(location(&response), Some("/login"), "{path}");
    }
    let html = app
        .submit("/guild/7/logs/test", "guild=8", StatusCode::UNPROCESSABLE_ENTITY)
        .await
        .unwrap();
    assert_eq!(
        summary(&html, "logs-test"),
        Some("Not sent: invalid value for `guild`")
    );
    assert_eq!(choices(&pool, 8).await.unwrap(), stored);
    let logging = app.app.settings.logging.get(8).await.unwrap();
    assert_eq!(logging.ignored_user_ids, [6]);
    assert_eq!(queued_logs(&pool).await.unwrap(), []);
    pool.close().await;
}

#[test]
fn the_tags_are_those_the_marketplace_uses() {
    let used: Vec<_> = marketplace::setup::tag_uses().collect();
    let shown: Vec<_> = MARKET_TAGS.iter().map(|tag| (tag.key, tag.label)).collect();

    assert_eq!(shown, used);
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_a_newly_picked_verified_role_has_to_be_assignable(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    let settings = &app.app.settings;
    let admins = role_json(202, "Admins", 3)
        .replace(r#""permissions":"0""#, r#""permissions":"8""#);
    app.discord.reply(
        "GET",
        "/guilds/9/roles",
        200,
        &list(&[role_json(9, "@everyone", 0), admins]),
    );
    let body = |guild: u64, role: u64| {
        format!(
            "guild={guild}&rules_channel_id=&general_channel_id=&spoiler_channel_id=&artist_role_id=&sleep_role_id=&verified_role_id={role}"
        )
    };

    let html = app
        .submit("/guild/9/settings", &body(9, 202), StatusCode::UNPROCESSABLE_ENTITY)
        .await
        .unwrap();
    let reason = field_error(&html, "server-settings-verified-role-id");
    assert!(
        reason.is_some_and(|r| r.starts_with("This role has elevated permissions")),
        "{html}"
    );
    assert_eq!(settings.roles.get(9).await.unwrap().verified_role_id, None);
    assert_eq!(selected(&html, "server-settings-verified-role-id"), Some("202"));

    // The member of guild 7 manages the server but not its roles.
    let html = app
        .submit("/guild/7/settings", &body(7, 201), StatusCode::UNPROCESSABLE_ENTITY)
        .await
        .unwrap();
    assert_eq!(
        field_error(&html, "server-settings-verified-role-id"),
        Some("You need the Manage Roles permission to set up roles.")
    );
    assert_eq!(settings.roles.get(7).await.unwrap().verified_role_id, None);

    for (guild, role) in [(9, 202), (7, 201)] {
        settings
            .roles
            .update_unlogged(guild, |p| p.verified_role_id = Some(role))
            .await
            .unwrap();
        let id = guild.cast_unsigned();
        app.redirected(
            &format!("/guild/{guild}/settings"),
            &body(id, role.cast_unsigned()),
            &format!("/guild/{guild}/settings#server-settings"),
        )
        .await
        .unwrap();
        assert_eq!(
            settings.roles.get(guild).await.unwrap().verified_role_id,
            Some(role)
        );
    }
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn failures_re_render_with_the_reason_at_the_form_and_the_field(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    let settings = &app.app.settings;
    settings
        .channels
        .update_unlogged(7, |p| p.rules_channel_id = Some(101))
        .await
        .unwrap();

    let html = app
        .submit(
            "/guild/7/settings",
            "guild=7&rules_channel_id=100&general_channel_id=&spoiler_channel_id=&artist_role_id=999&sleep_role_id=200&verified_role_id=",
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await
        .unwrap();
    assert!(html.contains(&title("Server settings")), "{html}");
    assert_eq!(
        summary(&html, "server-settings"),
        Some("Not saved: that role is not in this server")
    );
    assert!(
        has_summary(
            &html,
            "server-settings",
            "Not saved: that role is not in this server"
        ),
        "{html}"
    );
    assert_eq!(
        settings.channels.get(7).await.unwrap().rules_channel_id,
        Some(101),
        "nothing is written when any id is foreign"
    );
    assert_eq!(settings.roles.get(7).await.unwrap().sleep_role_id, None);
    assert_eq!(
        selected(&html, "server-settings-rules-channel-id"),
        Some("100"),
        "the typed values stay"
    );
    assert_eq!(selected(&html, "server-settings-artist-role-id"), Some("999"));
    assert_eq!(selected(&html, "server-settings-sleep-role-id"), Some("200"));
    assert!(!html.contains("error running server function"), "{html}");

    for (body, message, field) in [
        (
            "guild=8&rules_channel_id=&general_channel_id=&spoiler_channel_id=&artist_role_id=&sleep_role_id=&verified_role_id=",
            "invalid value for `guild`",
            None,
        ),
        (
            "guild=7&rules_channel_id=&general_channel_id=&spoiler_channel_id=&artist_role_id=&sleep_role_id=&verified_role_id=&x=1",
            "unknown field `x`",
            None,
        ),
        (
            "guild=7&rules_channel_id=&general_channel_id=&spoiler_channel_id=&artist_role_id=&sleep_role_id=",
            "missing field `verified_role_id`",
            Some("server-settings-verified-role-id"),
        ),
        (
            "guild=7&rules_channel_id=&rules_channel_id=&general_channel_id=&spoiler_channel_id=&artist_role_id=&sleep_role_id=&verified_role_id=",
            "duplicate field `rules_channel_id`",
            Some("server-settings-rules-channel-id"),
        ),
    ] {
        let html = app
            .submit("/guild/7/settings", body, StatusCode::UNPROCESSABLE_ENTITY)
            .await
            .unwrap();
        assert_eq!(
            summary(&html, "server-settings"),
            Some(format!("Not saved: {message}").as_str()),
            "{body}"
        );
        if let Some(id) = field {
            assert_eq!(field_error(&html, id), Some(message), "{body}: {html}");
            assert!(
                canonical(&html).contains(&format!(
                    r#"aria-describedby="{id}-error" aria-invalid="true""#
                )),
                "{body}: {html}"
            );
        } else {
            assert!(!html.contains("field-error"), "{body}: {html}");
        }
    }
    assert_eq!(settings.channels.get(7).await.unwrap().rules_channel_id, Some(101));

    let html = app
        .submit(
            "/guild/7/honeypot",
            "guild=7&channel_id=abc&exempt_admins=true&exempt_role_id=&purge_seconds=&points=",
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await
        .unwrap();
    assert_eq!(
        summary(&html, "honeypot-settings"),
        Some(
            "Not saved: `abc` is not a valid channel id. Leave the field blank to clear it."
        )
    );
    assert_eq!(selected(&html, "honeypot-settings-exempt-admins"), Some("true"));
    assert!(!settings.honeypot.get(7).await.unwrap().exempt_admins);

    let html = app
        .submit(
            "/guild/7/lfg",
            "guild=7&lfg_channel_id=&lfg_role_id=&lfg_scheduled_thread_id=301",
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await
        .unwrap();
    assert_eq!(
        summary(&html, "lfg-settings"),
        Some("Not saved: that channel is not in this server")
    );
    assert_eq!(value(&html, "lfg-settings-lfg-scheduled-thread-id"), Some("301"));

    let html = app
        .submit(
            "/guild/7/temp-voice/create",
            "guild=7&temp_voice_category=",
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await
        .unwrap();
    assert_eq!(
        summary(&html, "temp-voice-create"),
        Some("Not created: select a category first")
    );
    assert_eq!(
        field_error(&html, "temp-voice-create-temp-voice-category"),
        Some("select a category first")
    );
    assert_eq!(
        summary(&html, "temp-voice-settings"),
        None,
        "the other form is untouched"
    );
    for (body, message) in [
        ("guild=8&temp_voice_category=102", "invalid value for `guild`"),
        (
            "guild=7&temp_voice_category=102&artist_role_id=",
            "unknown field `artist_role_id`",
        ),
    ] {
        let html = app
            .submit(
                "/guild/7/temp-voice/create",
                body,
                StatusCode::UNPROCESSABLE_ENTITY,
            )
            .await
            .unwrap();
        assert_eq!(
            summary(&html, "temp-voice-create"),
            Some(format!("Not created: {message}").as_str()),
            "{body}"
        );
    }
    let html = app
        .submit(
            "/guild/7/temp-voice",
            "guild=7&temp_voice_category=102&temp_voice_creator_channel=103&x=1",
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await
        .unwrap();
    assert_eq!(
        summary(&html, "temp-voice-settings"),
        Some("Not saved: unknown field `x`")
    );
    assert_eq!(app.discord.count("POST", "/guilds/7/channels"), 0);

    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_header_switch_turns_a_command_module_on_and_off(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    let modules = &app.app.modules;
    modules.set(7, Slot::Zayden, "music", true).await.unwrap();

    let html = app
        .redirected(
            "/guild/7/music/module",
            "guild=7&enabled=false",
            "/guild/7/music",
        )
        .await
        .unwrap();
    modules.refresh(7, Slot::Zayden).await.unwrap();
    assert_eq!(
        modules.states(7, Slot::Zayden).await.unwrap().get("music").copied(),
        Some(false)
    );
    assert_eq!(top_flash(&html), Some("Music turned off."));
    assert!(html.contains(r#"aria-checked="false" aria-label="Music module" name="enabled" value="true""#), "{html}");
    assert!(
        html.contains(&format!(
            r#"<span class="{LAMP_OFF}" aria-hidden="true"></span>"#
        )),
        "{html}"
    );

    for (path, page, label) in [
        ("/guild/7/family/module", "/guild/7/family", "Family"),
        ("/guild/7/honeypot/module", "/guild/7/honeypot", "Honeypot"),
        ("/guild/7/marketplace/module", "/guild/7/marketplace", "Marketplace"),
        ("/guild/7/moderation/module", "/guild/7/moderation", "Moderation"),
    ] {
        let html = app.redirected(path, "guild=7&enabled=true", page).await.unwrap();
        assert_eq!(
            top_flash(&html),
            Some(format!("{label} turned on.").as_str()),
            "{path}"
        );
        assert!(
            html.contains(&format!(
                r#"aria-checked="true" aria-label="{label} module""#
            )),
            "{html}"
        );
    }

    let html = app
        .submit(
            "/guild/7/music/module",
            "guild=7&enabled=on",
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await
        .unwrap();
    assert!(html.contains(&title("Music")), "{html}");
    assert!(
        canonical(&html).contains(&canonical(&format!(
            r#"<div class="{ERROR_ALERT} error" role="alert">{ALERT_TITLE}Not changed: invalid value for `enabled`</p></div>"#
        ))),
        "{html}"
    );
    let html = app
        .submit(
            "/guild/7/music/module",
            "guild=8&enabled=true",
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await
        .unwrap();
    assert!(html.contains("Not changed: invalid value for `guild`"), "{html}");
    modules.refresh(7, Slot::Zayden).await.unwrap();
    assert_eq!(
        modules.states(7, Slot::Zayden).await.unwrap().get("music").copied(),
        Some(false)
    );

    let response = app
        .post("/guild/7/music/module", "guild=7&enabled=true", None)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), Some("/login"));

    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_module_switched_off_on_its_page_is_logged(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    register_bot(&pool).await.unwrap();
    app.app.modules.set(7, Slot::Zayden, "music", true).await.unwrap();
    choose(&pool, 7, &[(Source::Settings, Choice::Channel(100))]).await.unwrap();

    app.redirected(
        "/guild/7/music/module",
        "guild=7&enabled=false",
        "/guild/7/music",
    )
    .await
    .unwrap();

    let entries = queued_logs(&pool).await.unwrap();
    let [(100, entry)] = entries.as_slice() else {
        panic!("one entry: {entries:?}");
    };
    for text in ["Module switched off", "**Module:** Music", "**By:** <@41> (`41`)"]
    {
        assert!(entry.contains(text), "{text}: {entry}");
    }
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_changed_setting_is_logged_with_who_changed_it(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();
    register_bot(&pool).await.unwrap();
    choose(&pool, 7, &[(Source::Settings, Choice::Channel(100))]).await.unwrap();
    let body = "guild=7&max_partners=4";
    let done = "/guild/7/family#family-settings";

    app.redirected("/guild/7/family", body, done).await.unwrap();

    let entries = queued_logs(&pool).await.unwrap();
    let [(100, entry)] = entries.as_slice() else {
        panic!("one entry: {entries:?}");
    };
    for line in
        ["**By:** <@41> (`41`)", "**Settings:** Family", "**Max partners:** 1 → 4"]
    {
        assert!(entry.contains(line), "{line}: {entry}");
    }

    app.redirected("/guild/7/family", body, done).await.unwrap();
    assert_eq!(queued_logs(&pool).await.unwrap(), [], "nothing changed");
    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn pages_report_what_they_cannot_load(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(&pool).await.unwrap();

    for path in ["/guild/7/settings", "/guild/7/ai", "/guild/7/temp-voice"] {
        let response = app.get(path, None).await.unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
        assert_eq!(location(&response), Some("/login"), "{path}");
    }
    let response =
        app.post("/guild/7/family", "guild=7&max_partners=3", None).await.unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), Some("/login"));
    assert_eq!(app.app.settings.family.get(7).await.unwrap().max_partners, 1);

    let html = app.page("/guild/8/music").await.unwrap();
    let main = main_content(&html);
    assert!(canonical(main).contains(&canonical(&format!(r#"<section class="{ERROR_PANEL}" role="alert" aria-labelledby="load-error-title"><h2 class="error-title" id="load-error-title">Couldn't load these settings</h2><p class="m-0 text-text-2">You need Manage Server in this server to change its settings.</p><div class="flex flex-wrap gap-2"><a href="/guild/8/music" class="{}">Try again</a><a href="/guilds" class="{}">Back to servers</a></div></section>"#, support::btn("primary"), support::btn("secondary")))), "{main}");
    assert!(!main.contains("<form"), "{main}");

    let html = app
        .submit(
            "/guild/8/family",
            "guild=8&max_partners=3",
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await
        .unwrap();
    assert_eq!(summary(&html, "page"), Some("Not saved: forbidden"));
    assert!(html.contains("Couldn't load these settings"), "{html}");
    let html = app
        .submit(
            "/guild/8/temp-voice/create",
            "guild=8&temp_voice_category=102",
            StatusCode::UNPROCESSABLE_ENTITY,
        )
        .await
        .unwrap();
    assert!(html.contains("Couldn't load these settings"), "{html}");
    assert_eq!(app.discord.count("POST", "/guilds/8/channels"), 0);

    let html = app.page("/guild/abc/settings").await.unwrap();
    assert!(html.contains(r#"<p class="m-0 text-text-2">That address doesn't name a Discord server.</p>"#), "{html}");

    let locked = |id: &str, name: &str, list: &str| {
        canonical(&format!(
            r#"<select class="{SELECT}" id="{id}" aria-describedby="{id}-help" disabled=""><option selected="">(not set)</option></select>{CHEVRON}</span><input type="hidden" name="{name}" value=""><p class="{FIELD_HELP}" id="{id}-help">Couldn't reach Discord, so the {list} list is unavailable. Saving keeps the current value.</p>"#
        ))
    };
    let html = app.page("/guild/9/settings").await.unwrap();
    assert_eq!(selected(&html, "server-settings-rules-channel-id"), Some(""));
    let artist = locked("server-settings-artist-role-id", "artist_role_id", "role");
    assert!(canonical(&html).contains(&artist), "{html}");
    assert_eq!(count(&html, "Saving keeps the current value."), 3, "{html}");

    let html = app.page("/guild/10/settings").await.unwrap();
    let rules =
        locked("server-settings-rules-channel-id", "rules_channel_id", "channel");
    assert!(canonical(&html).contains(&rules), "{html}");
    assert_eq!(selected(&html, "server-settings-artist-role-id"), Some(""));
    assert!(!html.contains("error running server function"), "{html}");
    app.redirected(
        "/guild/10/settings",
        "guild=10&rules_channel_id=&general_channel_id=&spoiler_channel_id=&artist_role_id=&sleep_role_id=&verified_role_id=",
        "/guild/10/settings#server-settings",
    )
    .await
    .unwrap();
    app.redirected(
        "/guild/10/temp-voice",
        "guild=10&temp_voice_category=&temp_voice_creator_channel=",
        "/guild/10/temp-voice#temp-voice-settings",
    )
    .await
    .unwrap();

    pool.close().await;
}

/// Seeded so the account menu never asks Discord for the signed-in user.
async fn seed_users(users: &SessionUsersCache, ids: &[i64]) {
    for &id in ids {
        users
            .insert(id, SessionUser {
                id: id.to_string(),
                name: format!("User {id}"),
                avatar: None,
            })
            .await;
    }
}
