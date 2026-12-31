//! The leaderboards, levels, reaction-role, greetings and game pages through
//! the app router, against Postgres and a stand-in Discord API.
//!
//! Sessions and Discord guild lists come from seeded caches. The bot's Discord
//! client is pointed at a local server that answers the endpoints each case
//! registers and records every request, so a case can also assert what was
//! never sent. Each `#[sqlx::test]` builds one full app state and runs its
//! scenarios in sequence, with a database pool of three connections.

use std::error::Error;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use ::levels::XpSource;
use contracts::eligibility::RewardRules;
use contracts::{BoardProvider, StatSource};
use counting::CountingBoards;
use counting::state::CountingState;
use counting::stats::CountingStats;
use http_body_util::BodyExt;
use secrecy::SecretString;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use topcoat::Result as ViewResult;
use topcoat::asset::{AssetBundle, RouterBuilderAssetExt};
use topcoat::context::Cx;
use topcoat::router::request::Request;
use topcoat::router::response::Response;
use topcoat::router::{
    Body,
    Router,
    RouterBuilder,
    StatusCode,
    header,
    page,
    path_param,
};
use topcoat::view::{View, view};
use twilight_model::channel::ChannelType;
use twilight_model::guild::Permissions;
use twilight_model::id::Id;
use twilight_model::user::CurrentUserGuild;
use url::form_urlencoded;
use web::app::guild::guild_id::engagement::greetings::channel_section;
use web::app::guild::guild_id::engagement::{
    GREETINGS_TITLE,
    LEADERBOARDS_TITLE,
    LEVELS_TITLE,
    REACTION_ROLES_TITLE,
    REWARDS_TITLE,
};
use web::auth::{ChannelInfo, SessionUser};
use web::components::brand::LOGO;
use web::document::{PENDING_SUBMIT, STYLESHEET};
use web::state::{
    DiscordState,
    SessionIdentity,
    SessionUsersCache,
    UserGuildsCache,
    WebState,
};
use zayden_app::applications::{ApplicationStore, NewApplication, Slot};
use zayden_app::config::BotConfig;
use zayden_app::entitlement::{EntitlementScope, Tier};
use zayden_app::guilds::GuildPresence;
use zayden_app::mod_log::Editor;
use zayden_app::state::AppState as ZaydenAppState;
use zayden_app::stats::{self, Bump, StatDef};
use zayden_app::tasks::ScheduledTasks;

mod canonical;
mod support;

use canonical::canonical;

type TestResult<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

const BY: Editor = Editor { user: 5, slot: Slot::Zayden };
const INPUT: &str = "h-9 max-md:h-11 w-full min-w-0 rounded-lg border border-input bg-popover px-3 text-sm transition-colors outline-none placeholder:text-muted-foreground file:mr-3 file:h-full file:border-0 file:bg-transparent file:text-sm file:font-medium focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 aria-invalid:border-destructive aria-invalid:focus-visible:ring-destructive focus-visible:ring-offset-background disabled:pointer-events-none disabled:opacity-50";
const SELECT: &str = "h-9 max-md:h-11 w-full appearance-none items-center rounded-lg border border-input bg-popover pr-8 pl-3 text-left text-sm transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 aria-invalid:border-destructive aria-invalid:focus-visible:ring-destructive focus-visible:ring-offset-background disabled:pointer-events-none [&amp;::picker(select)]:[appearance:base-select] [&amp;::picker(select)]:mt-1 [&amp;::picker(select)]:rounded-lg [&amp;::picker(select)]:border [&amp;::picker(select)]:border-border [&amp;::picker(select)]:bg-popover [&amp;::picker(select)]:p-1 [&amp;::picker(select)]:text-popover-foreground [&amp;::picker(select)]:shadow-sm [&amp;::picker-icon]:hidden [&amp;_optgroup>legend]:px-2 [&amp;_optgroup>legend]:py-1.5 [&amp;_optgroup>legend]:text-xs [&amp;_optgroup>legend]:font-medium [&amp;_optgroup>legend]:text-muted-foreground [&amp;_optgroup>legend]:cursor-default [&amp;_optgroup>legend]:select-none [&amp;_option]:flex [&amp;_option]:items-center [&amp;_option]:gap-2 [&amp;_option]:rounded-md [&amp;_option]:px-2 [&amp;_option]:py-1.5 [&amp;_option]:text-sm [&amp;_option]:outline-none [&amp;_option:hover]:bg-foreground/5 [&amp;_option:focus]:bg-foreground/5 [&amp;_option:checked]:font-medium [&amp;_option::checkmark]:order-1 [&amp;_option::checkmark]:ml-auto [&amp;_option::checkmark]:size-4 [&amp;_option::checkmark]:shrink-0 [&amp;_option::checkmark]:content-[''] [&amp;_option::checkmark]:bg-muted-foreground [&amp;_option::checkmark]:[mask-size:100%_100%] [&amp;_option::checkmark]:[mask-image:var(--select-checkmark)]";
const SELECT_OPEN: &str = r#"<span class="relative block has-[:disabled]:opacity-50 [&amp;>select]:[appearance:base-select] [&amp;:has(select:open)>svg]:rotate-180" style=""#;
const ADMIN: &str = "session=admin-token";
const MEMBER: &str = "session=member-token";
const OPERATOR: &str = "session=operator-token";
const APP_ID: u64 = 123_456_789;
const MARIA_ID: u64 = 987_654_321;
const AVATAR: &str = "abcdef0123456789abcdef0123456789";
const TEST_POOL_CONNECTIONS: u32 = 3;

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

    fn get(&self, path: &str, body: &str) {
        self.reply("GET", path, 200, body);
    }

    fn hits(&self, method: &str, prefix: &str) -> Vec<Hit> {
        locked(&self.hits)
            .iter()
            .filter(|h| h.method == method && h.path.starts_with(prefix))
            .cloned()
            .collect()
    }

    fn count(&self, method: &str, prefix: &str) -> usize {
        self.hits(method, prefix).len()
    }
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn user_json(
    id: u64,
    name: &str,
    global: Option<&str>,
    avatar: Option<&str>,
) -> String {
    let global = global.map_or_else(|| "null".to_owned(), |g| format!("\"{g}\""));
    let avatar = avatar.map_or_else(|| "null".to_owned(), |a| format!("\"{a}\""));
    format!(
        r#"{{"id":"{id}","username":"{name}","global_name":{global},"avatar":{avatar},"discriminator":"0","bot":false}}"#
    )
}

fn guild_json(id: u64, owner: u64) -> String {
    format!(
        r#"{{"afk_channel_id":null,"afk_timeout":300,"application_id":null,"banner":null,"default_message_notifications":0,"description":null,"discovery_splash":null,"emojis":[],"explicit_content_filter":0,"features":[],"icon":null,"id":"{id}","large":false,"mfa_level":0,"name":"Guild {id}","nsfw_level":0,"owner_id":"{owner}","preferred_locale":"en-US","premium_progress_bar_enabled":false,"public_updates_channel_id":null,"roles":[],"rules_channel_id":null,"splash":null,"system_channel_flags":0,"system_channel_id":null,"vanity_url_code":null,"verification_level":0}}"#
    )
}

fn channel_json(id: u64, name: &str, kind: u8, position: u32) -> String {
    format!(r#"{{"id":"{id}","type":{kind},"name":"{name}","position":{position}}}"#)
}

fn role_json(id: u64, name: &str, position: i64) -> String {
    format!(
        r#"{{"color":0,"colors":{{"primary_color":0}},"hoist":false,"id":"{id}","managed":false,"mentionable":false,"name":"{name}","permissions":"0","position":{position},"flags":0}}"#
    )
}

fn role_with(id: u64, name: &str, managed: bool, permissions: &str) -> String {
    format!(
        r#"{{"color":0,"colors":{{"primary_color":0}},"hoist":false,"id":"{id}","managed":{managed},"mentionable":false,"name":"{name}","permissions":"{permissions}","position":1,"flags":0}}"#
    )
}

fn message_json(id: u64, channel: u64) -> String {
    format!(
        r#"{{"attachments":[],"author":{},"channel_id":"{channel}","content":"","edited_timestamp":null,"embeds":[],"id":"{id}","mention_everyone":false,"mention_roles":[],"mentions":[],"pinned":false,"timestamp":"2020-01-01T00:00:00.000000+00:00","tts":false,"type":0}}"#,
        user_json(APP_ID, "zayden", None, None)
    )
}

fn command_json(id: u64, name: &str) -> String {
    format!(
        r#"{{"id":"{id}","application_id":"{APP_ID}","name":"{name}","description":"d","type":1,"version":"1","options":[]}}"#
    )
}

fn permissions_json(
    guild: u64,
    command: u64,
    entries: &[(u64, u8, bool)],
) -> String {
    let entries = entries
        .iter()
        .map(|(id, kind, allow)| {
            format!(r#"{{"id":"{id}","type":{kind},"permission":{allow}}}"#)
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"application_id":"{APP_ID}","guild_id":"{guild}","id":"{command}","permissions":[{entries}]}}"#
    )
}

fn list(items: &[String]) -> String {
    format!("[{}]", items.join(","))
}

fn bundle_dir() -> TestResult<PathBuf> {
    static DIR: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    DIR.get_or_init(|| write_bundle().map_err(|e| e.to_string()))
        .clone()
        .map_err(Into::into)
}

fn write_bundle() -> TestResult<PathBuf> {
    let dir = std::env::temp_dir()
        .join(format!("web-engagement-pages-assets-{}", std::process::id()));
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

fn config(maria_id: Option<u64>) -> BotConfig {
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
        zayden_id: APP_ID,
        maria_id,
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

fn guild(id: u64, name: &str, permissions: Permissions) -> CurrentUserGuild {
    CurrentUserGuild {
        id: Id::new(id),
        name: name.to_owned(),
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
    user_guilds: UserGuildsCache,
    pool: PgPool,
    discord: Discord,
    app: Arc<ZaydenAppState>,
}

struct Answer {
    status: StatusCode,
    html: String,
    location: Option<String>,
    flash: Option<String>,
}

fn web_state(
    pool: PgPool,
    maria_id: Option<u64>,
) -> TestResult<(WebState, Discord, Arc<ZaydenAppState>)> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let discord = Discord::start()?;
    let config = config(maria_id);
    let app = Arc::new(ZaydenAppState::new(pool, &config));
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

    Ok((state, discord, app))
}

fn harness_without_database(pool: PgPool) -> TestResult<Harness> {
    let (state, discord, app) = web_state(pool.clone(), None)?;
    let user_guilds = state.discord.user_guilds.clone();
    let base =
        web::router().assets(AssetBundle::load_dir(bundle_dir()?)?).with(state);

    Ok(Harness { router: base.build(), user_guilds, pool, discord, app })
}

async fn harness(
    pool: PgPool,
    extra: impl FnOnce(RouterBuilder) -> RouterBuilder,
) -> TestResult<Harness> {
    harness_with(pool, None, extra).await
}

async fn harness_with(
    pool: PgPool,
    maria_id: Option<u64>,
    extra: impl FnOnce(RouterBuilder) -> RouterBuilder,
) -> TestResult<Harness> {
    let (state, discord, app) = web_state(pool.clone(), maria_id)?;

    for (token, user_id) in
        [("admin-token", 41), ("member-token", 43), ("operator-token", 44)]
    {
        state
            .sessions
            .insert(token.to_owned(), SessionIdentity {
                user_id,
                access_token: format!("{token}-access"),
            })
            .await;
    }
    state
        .discord
        .user_guilds
        .insert(
            41,
            Arc::from([
                guild(7, "Guild 7", Permissions::MANAGE_GUILD),
                guild(11, "Guild 11", Permissions::MANAGE_GUILD),
                guild(12, "Guild 12", Permissions::ADMINISTRATOR),
            ]),
        )
        .await;
    state
        .discord
        .user_guilds
        .insert(43, Arc::from([guild(7, "Guild 7", Permissions::SEND_MESSAGES)]))
        .await;
    state.discord.user_guilds.insert(44, Arc::from([])).await;
    seed_users(&state.discord.users, &[41, 43, 44]).await;
    sqlx::query!(
        "INSERT INTO web_user_roles (discord_user_id, role) VALUES ($1, $2)",
        44_i64,
        "operator"
    )
    .execute(&pool)
    .await?;

    let user_guilds = state.discord.user_guilds.clone();
    let base =
        web::router().assets(AssetBundle::load_dir(bundle_dir()?)?).with(state);

    Ok(Harness { router: extra(base).build(), user_guilds, pool, discord, app })
}

impl Harness {
    async fn send(&self, request: Request<Body>) -> TestResult<Answer> {
        let response = self.router.handle(request).await;
        let status = response.status();
        let location = response
            .headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let flash = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .find(|value| {
                value.starts_with("flash=") && !value.starts_with("flash=;")
            })
            .and_then(|value| value.split(';').next())
            .map(str::to_owned);
        Ok(Answer { status, html: body_text(response).await?, location, flash })
    }

    /// Opens the page a 303 leads to, carrying the flash it set.
    async fn follow(&self, reply: &Answer) -> TestResult<Answer> {
        let location = reply.location.as_deref().ok_or("no Location")?;
        let page = location.split('#').next().unwrap_or(location);
        let flash = reply.flash.as_deref().ok_or("the redirect set no flash")?;
        self.get(page, Some(&format!("{ADMIN}; {flash}"))).await
    }

    async fn get(&self, path: &str, cookie: Option<&str>) -> TestResult<Answer> {
        let mut request = Request::get(path);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        self.send(request.body(Body::empty())?).await
    }

    async fn post(
        &self,
        path: &str,
        fields: &[(&str, &str)],
        cookie: Option<&str>,
    ) -> TestResult<Answer> {
        let body = form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish();
        let mut request = Request::post(path)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        self.send(request.body(Body::from(body))?).await
    }

    async fn page(&self, path: &str) -> TestResult<String> {
        let reply = self.get(path, Some(ADMIN)).await?;
        if reply.status != StatusCode::OK {
            return Err(format!("{path} answered {}", reply.status).into());
        }
        Ok(reply.html)
    }

    async fn seed_guild(&self, id: i64) -> TestResult {
        sqlx::query!(
            "INSERT INTO guilds (id) VALUES ($1) ON CONFLICT DO NOTHING",
            id
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn seed_user(&self, id: i64) -> TestResult {
        sqlx::query!(
            "INSERT INTO users (id, username) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            id,
            format!("user{id}")
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn seed_mapping(
        &self,
        guild_id: i64,
        channel: i64,
        message: i64,
        role: i64,
        emoji: &str,
    ) -> TestResult {
        self.seed_guild(guild_id).await?;
        sqlx::query!(
            "INSERT INTO reaction_roles (guild_id, channel_id, message_id, role_id, emoji) \
             VALUES ($1, $2, $3, $4, $5)",
            guild_id,
            channel,
            message,
            role,
            emoji
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn mappings(&self, guild_id: i64) -> TestResult<Vec<String>> {
        Ok(sqlx::query!(
            "SELECT channel_id, message_id, role_id, emoji FROM reaction_roles \
             WHERE guild_id = $1 ORDER BY id",
            guild_id
        )
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(|r| {
            format!("{}/{}/{}/{}", r.channel_id, r.message_id, r.role_id, r.emoji)
        })
        .collect())
    }

    async fn images(&self, guild_id: i64, kind: &str) -> TestResult<Vec<String>> {
        Ok(sqlx::query_scalar!(
            "SELECT url FROM greeting_images WHERE guild_id = $1 AND kind = $2 ORDER BY id",
            guild_id,
            kind
        )
        .fetch_all(&self.pool)
        .await?)
    }

    fn guild_directory(&self, guild: u64) {
        self.discord.get(
            &format!("/guilds/{guild}/channels"),
            &list(&[
                channel_json(21, "chat", 0, 2),
                channel_json(20, "rules", 0, 1),
                channel_json(22, "bots", 0, 3),
                channel_json(23, "Lounge", 4, 0),
            ]),
        );
        self.discord.get(
            &format!("/guilds/{guild}/roles"),
            &list(&[
                role_json(guild, "@everyone", 0),
                role_json(30, "Member", 1),
                role_json(31, "Mod", 2),
            ]),
        );
    }

    fn mock_free_guild(&self, guild: u64) {
        self.discord.get(&format!("/guilds/{guild}"), &guild_json(guild, 1));
        self.discord.get(&format!("/applications/{APP_ID}/commands"), "[]");
        self.discord
            .get(&format!("/applications/{APP_ID}/guilds/{guild}/commands"), "[]");
    }
}

async fn body_text(response: Response) -> TestResult<String> {
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok(opaque_ids(&normalize(&String::from_utf8(bytes.to_vec())?)))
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

fn title(text: &str) -> String {
    format!("<title>{text}</title>")
}

fn login_redirect(reply: &Answer) -> bool {
    reply.status == StatusCode::SEE_OTHER
        && reply.location.as_deref() == Some("/login")
}

/// The attribute value after `marker`, up to the next quote.
fn attribute_after<'a>(html: &'a str, marker: &str) -> Option<&'a str> {
    let (_, tail) = html.split_once(marker)?;
    tail.split_once('"').map(|(value, _)| value)
}

/// A table row: the subject as the row header, then the numeric cells.
fn row(
    rank: u32,
    subject: &str,
    avatar: &str,
    name: &str,
    cells: &[(&str, &str)],
) -> String {
    let cells = cells
        .iter()
        .map(|(label, value)| {
            format!(
                r#"<td class="{TD} num" role="cell" data-label="{label}">{value}</td>"#
            )
        })
        .collect::<Vec<_>>()
        .concat();
    format!(
        r#"<tr class="{ROW}" role="row"><td class="{TD} num" role="cell" data-label="Rank">{rank}</td><th class="{TH}" scope="row" role="rowheader" data-label="{subject}">{avatar}<span class="truncate font-semibold text-text">{name}</span></th>{cells}</tr>"#
    )
}

fn level_row(
    rank: u32,
    avatar: &str,
    name: &str,
    level: &str,
    total: &str,
    messages: &str,
) -> String {
    row(rank, "Member", avatar, name, &[
        ("Level", level),
        ("Total XP", total),
        ("Messages", messages),
    ])
}

const TABLE: &str = "w-full caption-bottom border-collapse border-border text-sm [:not(:first-child)>&amp;]:border-t [:not(:last-child)>&amp;]:border-b data-table";
const CAPTION: &str = "mt-4 text-sm text-muted-foreground visually-hidden";
const THEAD: &str = "bg-foreground/5 [&amp;_tr]:border-b";
const TBODY: &str = "[&amp;_tr:last-child]:border-0";
const ROW: &str = "border-b border-border transition-colors hover:bg-foreground/5";
const TH: &str = "p-3 text-left align-middle font-medium whitespace-nowrap text-muted-foreground first:pl-6 last:pr-6";
const TD: &str = "p-3 align-middle whitespace-nowrap first:pl-6 last:pr-6";
const TABS_LIST: &str =
    "inline-flex w-fit items-center gap-1 rounded-lg border border-border p-1";
const TRIGGER: &str = "inline-flex shrink-0 cursor-pointer items-center justify-center gap-2 rounded-md px-3 py-1.5 text-sm font-medium whitespace-nowrap transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background text-muted-foreground hover:bg-foreground/5 hover:text-foreground aria-[current=page]:bg-foreground/10 aria-[current=page]:text-foreground aria-[current=page]:hover:bg-foreground/10";
const PAGINATION: &str = "@container mx-auto flex w-full justify-center mt-5";
const PAGINATION_LIST: &str =
    "flex flex-row flex-wrap items-center justify-center gap-1";
const PAGE_LINK: &str = "inline-flex shrink-0 items-center justify-center border text-sm font-medium whitespace-nowrap transition-colors outline-none select-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background disabled:pointer-events-none disabled:opacity-50 cursor-pointer no-underline border-input text-foreground hover:bg-foreground/5 active:bg-foreground/10 size-9 rounded-lg max-md:size-11";
const PLACEHOLDER: &str = r#"<span class="w-[32px] h-[32px] rounded-(--radius-full) object-cover shrink-0 bg-line"></span>"#;
const EMPTY_STATE: &str = "flex flex-col items-start gap-2 max-w-(--form-max) py-8 px-6 border border-dashed border-line rounded-panel";
const ERROR_PANEL: &str = "flex flex-col gap-3 max-w-(--form-max) p-6 border border-solid border-danger rounded-panel bg-surface-1";
const IMAGE_GRID: &str =
    "grid grid-cols-[repeat(auto-fill,minmax(15rem,1fr))] gap-4 mb-6";
const FIELD_HELP: &str = "m-0 text-[13px] text-text-2";
const FLASH_TEXT: &str = r#"<span class="text-text">"#;
const ENTRY: &str = r#"data-label="Member" role="rowheader""#;
const CHEVRON_LEFT: &str = r#"<svg aria-hidden="true" viewBox="0 0 24 24" width="1em" style="vertical-align: -0.125em" height="1em"><g fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="2"><path d="m15 18-6-6 6-6"/></g></svg>"#;
const CHEVRON_RIGHT: &str = r#"<svg aria-hidden="true" viewBox="0 0 24 24" width="1em" style="vertical-align: -0.125em" height="1em"><g fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="2"><path d="m9 18 6-6-6-6"/></g></svg>"#;

fn board_head(caption: &str, columns: &[&str]) -> String {
    let columns = columns
        .iter()
        .map(|column| {
            format!(
                r#"<th class="{TH}" scope="col" role="columnheader">{column}</th>"#
            )
        })
        .collect::<Vec<_>>()
        .concat();
    format!(
        r#"<div class="w-full overflow-x-auto" data-slot="table"><table class="{TABLE}" role="table"><caption class="{CAPTION}">{caption}</caption><thead class="{THEAD}" role="rowgroup"><tr class="{ROW}" role="row">{columns}</tr></thead><tbody class="{TBODY}" role="rowgroup">"#
    )
}

fn avatar(id: u64, hash: &str) -> String {
    format!(
        r#"<img class="w-[32px] h-[32px] rounded-(--radius-full) object-cover shrink-0 bg-wash-2" src="https://cdn.discordapp.com/avatars/{id}/{hash}.png" alt="">"#
    )
}

/// A row of links, `active` being the text of the current one.
fn tabs(label: &str, active: &str, links: &[(&str, &str)]) -> String {
    let links = links
        .iter()
        .map(|(text, href)| {
            let current =
                if *text == active { r#" aria-current="page""# } else { "" };
            let href = href.replace('&', "&amp;");
            format!(r#"<a{current} class="{TRIGGER}" href="{href}">{text}</a>"#)
        })
        .collect::<Vec<_>>()
        .concat();
    canonical(&format!(
        r#"<nav aria-label="{label}"><div class="{TABS_LIST} flex-wrap">{links}</div></nav>"#
    ))
}

/// The scope tabs of the levels board.
fn scope(guild: u64, global: bool) -> String {
    let server = format!("/guild/{guild}/leaderboards?board=levels.xp");
    let world = format!("{server}&scope=global");
    tabs("Scope", if global { "Global" } else { "This server" }, &[
        ("This server", &server),
        ("Global", &world),
    ])
}

/// What a browser without JavaScript shows: streamed content sits in templates.
fn without_script(html: &str) -> &str {
    html.split_once("<template").map_or(html, |(shown, _)| shown)
}

/// The pagination for page `page` at `here`, with a previous and next link
/// only where those pages exist.
fn pager(
    previous: Option<&str>,
    page: u32,
    here: &str,
    next: Option<&str>,
) -> String {
    let ghost = support::btn("ghost");
    let previous = previous.map_or_else(String::new, |href| {
        format!(
            r#"<li><a class="{ghost}" href="{href}">{CHEVRON_LEFT}<span class="sr-only @xs:not-sr-only">Previous</span></a></li>"#
        )
    });
    let next = next.map_or_else(String::new, |href| {
        format!(
            r#"<li><a class="{ghost}" href="{href}"><span class="sr-only @xs:not-sr-only">Next</span>{CHEVRON_RIGHT}</a></li>"#
        )
    });
    format!(
        r#"<nav aria-label="pagination" class="{PAGINATION}"><ul class="{PAGINATION_LIST}">{previous}<li><a aria-current="page" class="{PAGE_LINK}" href="{here}">{page}</a></li>{next}</ul></nav>"#
    )
}

fn empty_board(title: &str, text: &str) -> String {
    format!(
        r#"<div class="{EMPTY_STATE}"><h2 class="m-0 text-[17px] font-semibold">{title}</h2><p class="m-0 mb-2 text-text-2">{text}</p></div>"#
    )
}

fn past_the_end(first: &str) -> String {
    let primary = support::btn("primary");
    format!(
        r#"<div class="{EMPTY_STATE}"><h2 class="m-0 text-[17px] font-semibold">No one on this page</h2><p class="m-0 mb-2 text-text-2">No more entries on this page.</p><a href="{first}" class="{primary}">Back to page 1</a></div>"#
    )
}

/// The in-page error panel of a page that could not load its data.
fn load_error(title: &str, message: &str) -> String {
    format!(
        r#"<section class="{ERROR_PANEL}" role="alert" aria-labelledby="load-error-title"><h2 class="error-title" id="load-error-title">{title}</h2><p class="m-0 text-text-2">{message}</p><div class="flex flex-wrap gap-2">"#
    )
}

fn total_xp(level: i32, xp: i32) -> i64 {
    (0..level).map(|k| i64::from(::levels::level_up_xp(k))).sum::<i64>()
        + i64::from(xp)
}

async fn seed_guild_level(
    pool: &PgPool,
    guild: i64,
    user: i64,
    level: i32,
    xp: i32,
    messages: i64,
) -> TestResult {
    sqlx::query!(
        "INSERT INTO guild_levels (slot, guild_id, user_id, total_xp, xp, level, message_count) \
         VALUES ('zayden', $1, $2, $3, $4, $5, $6)",
        guild,
        user,
        total_xp(level, xp),
        xp,
        level,
        messages
    )
    .execute(pool)
    .await?;
    Ok(())
}

const FORBIDDEN: &str = "You need Manage Server in this server to open this page.";
const NOT_A_SERVER: &str = "That address doesn't name a Discord server.";

const LEVELS_BOARD: &str = "/guild/7/leaderboards?board=levels.xp";
const LEVEL_COLUMNS: &[&str] = &["Rank", "Member", "Level", "Total XP", "Messages"];

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_leaderboards_page_pages_a_board_by_links_and_names_its_members(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.seat_zayden(7).await.unwrap();
    app.seat_zayden(11).await.unwrap();

    let empty = app.page("/guild/11/leaderboards").await.unwrap();
    assert!(empty.contains(&title(LEADERBOARDS_TITLE)), "{empty}");
    assert!(
        empty.contains(
            r#"<div class="page-header"><div><h1>Leaderboards</h1><p class="page-lead">Who's on top, for every game and activity that keeps score.</p></div></div>"#
        ),
        "{empty}"
    );
    let canonical_empty = canonical(&empty);
    assert!(
        canonical_empty.contains(&tabs("Leaderboard", "Levels", &[
            ("Levels", "/guild/11/leaderboards?board=levels.xp"),
            ("Gambling", "/guild/11/leaderboards?board=gambling.coins"),
            ("Counting", "/guild/11/leaderboards?board=counting.users"),
            ("Arcade", "/guild/11/leaderboards?board=arcade.pie"),
            ("Trivia", "/guild/11/leaderboards?board=party.trivia"),
            ("Jellyfin", "/guild/11/leaderboards?board=jellyfin.all"),
            ("Chess", "/guild/11/leaderboards?board=discover.chess"),
        ])),
        "{empty}"
    );
    assert!(canonical_empty.contains(&scope(11, false)), "{empty}");
    assert!(
        canonical_empty.contains(&tabs("Board", "Levels", &[
            ("Levels", "/guild/11/leaderboards?board=levels.xp"),
            ("Voice time", "/guild/11/leaderboards?board=levels.voice"),
        ])),
        "{empty}"
    );
    for label in ["Bot", "Period"] {
        assert!(
            !empty.contains(&format!(r#"<nav aria-label="{label}">"#)),
            "{label}: {empty}"
        );
    }
    assert!(
        empty.contains(&empty_board(
            "No one on the board yet",
            "Nobody has earned XP yet."
        )),
        "{empty}"
    );
    assert!(!empty.contains("data-table"), "{empty}");
    assert!(!empty.contains(r#"aria-label="pagination""#), "{empty}");

    app.seed_guild(9).await.unwrap();
    for i in 0..13_i64 {
        app.seed_user(1000 + i).await.unwrap();
    }
    for i in 0..12_i64 {
        let level = 20 - i32::try_from(i).unwrap();
        let xp = 100 - i32::try_from(i).unwrap();
        seed_guild_level(&app.pool, 7, 1000 + i, level, xp, 5000 + i).await.unwrap();
    }
    seed_guild_level(&app.pool, 9, 1012, 90, 5000, 1).await.unwrap();
    app.discord.get(
        "/users/1000",
        &user_json(1000, "alice", Some("Alice A"), Some(AVATAR)),
    );
    app.discord.get(
        "/users/1001",
        &user_json(1001, "<b>bob</b><script>x()</script>&amp;", None, None),
    );
    app.discord.reply("GET", "/users/1002", 500, "{}");
    let total = |level, xp| zayden_core::FormatNum::format(&total_xp(level, xp));

    let first = app.page("/guild/7/leaderboards").await.unwrap();
    let canonical_first = canonical(without_script(&first));
    assert!(canonical_first.contains(&scope(7, false)), "{first}");
    for expected in [
        board_head("Levels \u{b7} This server, page 1", LEVEL_COLUMNS),
        level_row(
            1,
            &avatar(1000, AVATAR),
            "Alice A",
            "Level 20",
            &total(20, 100),
            "5,000",
        ),
        level_row(
            2,
            PLACEHOLDER,
            "&lt;b&gt;bob&lt;/b&gt;&lt;script&gt;x()&lt;/script&gt;&amp;amp;",
            "Level 19",
            &total(19, 99),
            "5,001",
        ),
        level_row(3, PLACEHOLDER, "User 1002", "Level 18", &total(18, 98), "5,002"),
        level_row(10, PLACEHOLDER, "User 1009", "Level 11", &total(11, 91), "5,009"),
        pager(None, 1, LEVELS_BOARD, Some(&format!("{LEVELS_BOARD}&amp;page=2"))),
    ] {
        assert!(
            canonical_first.contains(&canonical(&expected)),
            "{expected}\n{first}"
        );
    }
    assert_eq!(count(&canonical_first, ENTRY), 10, "{first}");
    assert!(!first.contains("User 1010"), "{first}");
    assert_eq!(app.discord.count("GET", "/users/"), 10);

    let second = app.page("/guild/7/leaderboards?page=2").await.unwrap();
    let canonical_second = canonical(&second);
    assert_eq!(count(&canonical_second, ENTRY), 2, "{second}");
    for expected in [
        board_head("Levels \u{b7} This server, page 2", LEVEL_COLUMNS),
        level_row(12, PLACEHOLDER, "User 1011", "Level 9", &total(9, 89), "5,011"),
        pager(Some(LEVELS_BOARD), 2, &format!("{LEVELS_BOARD}&amp;page=2"), None),
    ] {
        assert!(
            canonical_second.contains(&canonical(&expected)),
            "{expected}\n{second}"
        );
    }
    assert!(canonical_second.contains(&scope(7, false)), "{second}");

    let past = app.page("/guild/7/leaderboards?page=3").await.unwrap();
    let canonical_past = canonical(&past);
    assert!(
        canonical_past.contains(&canonical(&past_the_end(LEVELS_BOARD))),
        "{past}"
    );
    assert!(!past.contains("data-table"), "{past}");
    assert!(
        canonical_past.contains(&canonical(&pager(
            Some(&format!("{LEVELS_BOARD}&amp;page=2")),
            3,
            &format!("{LEVELS_BOARD}&amp;page=3"),
            None
        ))),
        "{past}"
    );

    let world = app.page("/guild/7/leaderboards?scope=global").await.unwrap();
    let canonical_world = canonical(&world);
    let world_board = format!("{LEVELS_BOARD}&amp;scope=global");
    for expected in [
        board_head("Levels \u{b7} Global, page 1", LEVEL_COLUMNS),
        level_row(1, PLACEHOLDER, "User 1012", "Level 90", &total(90, 5000), "1"),
        level_row(
            2,
            &avatar(1000, AVATAR),
            "Alice A",
            "Level 20",
            &total(20, 100),
            "5,000",
        ),
        pager(None, 1, &world_board, Some(&format!("{world_board}&amp;page=2"))),
    ] {
        assert!(
            canonical_world.contains(&canonical(&expected)),
            "{expected}\n{world}"
        );
    }
    assert!(canonical_world.contains(&scope(7, true)), "{world}");

    let lenient = app
        .page("/guild/7/leaderboards?board=x&scope=weird&period=y&bot=z&page=-4")
        .await
        .unwrap();
    assert!(canonical(&lenient).contains(&scope(7, false)), "{lenient}");
    assert!(lenient.contains("Alice A"), "{lenient}");

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_leaderboards_page_answers_only_admins_of_the_server(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.seat_zayden(7).await.unwrap();

    for query in ["", "?scope=global", "?board=counting.users&scope=global"] {
        let path = format!("/guild/7/leaderboards{query}");
        assert!(login_redirect(&app.get(&path, None).await.unwrap()), "{path}");

        for (path, cookie, reason) in [
            (path, MEMBER, FORBIDDEN),
            (format!("/guild/9/leaderboards{query}"), ADMIN, FORBIDDEN),
            (format!("/guild/abc/leaderboards{query}"), ADMIN, NOT_A_SERVER),
        ] {
            let reply = app.get(&path, Some(cookie)).await.unwrap();
            assert_eq!(reply.status, StatusCode::OK, "{path}");
            assert!(
                reply
                    .html
                    .contains(&load_error("Couldn't load the leaderboard", reason)),
                "{path}: {}",
                reply.html
            );
            assert!(!reply.html.contains("data-table"), "{path}");
            assert!(!reply.html.contains(r#"<nav aria-label="Scope">"#), "{path}");
        }
    }

    app.pool.close().await;
}

/// Counts for `user` in one channel, all time and this month.
async fn seed_counts(
    pool: &PgPool,
    (guild, channel): (i64, i64),
    user: i64,
    all_time: i64,
    month: i64,
) -> TestResult {
    sqlx::query!(
        "INSERT INTO counting_user_stats (channel_id, user_id, guild_id, correct, ranked) \
         VALUES ($1, $2, $3, $4, $4)",
        channel,
        user,
        guild,
        all_time
    )
    .execute(pool)
    .await?;
    sqlx::query!(
        "INSERT INTO counting_monthly (channel_id, month, user_id, guild_id, correct, ranked) \
         VALUES ($1, date_trunc('month', now() AT TIME ZONE 'UTC')::date, $2, $3, $4, $4)",
        channel,
        user,
        guild,
        month
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Adds to a member's scores in guild 7, as the bot's games do.
async fn seed_stats(
    pool: &PgPool,
    slot: Slot,
    user: i64,
    amounts: &[(StatDef, i64)],
) -> TestResult {
    let bumps: Vec<Bump> =
        amounts.iter().map(|&(stat, amount)| Bump { user, stat, amount }).collect();
    let mut conn = pool.acquire().await?;
    stats::bump(&mut conn, slot, Some(7), "seed", &bumps).await?;
    Ok(())
}

async fn seed_boards(app: &Harness) -> TestResult {
    app.seat_zayden(7).await?;
    app.guild_directory(7);
    for (id, name) in [(1000_u32, "alice"), (1001, "bob")] {
        app.seed_user(i64::from(id)).await?;
        app.discord
            .get(&format!("/users/{id}"), &user_json(id.into(), name, None, None));
    }

    sqlx::query!(
        "INSERT INTO gambling (slot, user_id, coins, gems) \
         VALUES ('zayden', 1000, 1234567, 3), ('zayden', 1001, 2000000, 0)"
    )
    .execute(&app.pool)
    .await?;
    sqlx::query!(
        "INSERT INTO gambling_guild_members (slot, guild_id, user_id) \
         VALUES ('zayden', 7, 1000)"
    )
    .execute(&app.pool)
    .await?;
    seed_stats(&app.pool, Slot::Zayden, 1000, &[
        (StatDef::counter("arcade.pie"), 4200),
        (StatDef::max("arcade.pie.best"), 1300),
        (StatDef::counter("jellyfin.guess"), 1500),
        (StatDef::counter("jellyfin.guess.correct"), 12),
        (StatDef::counter("jellyfin.guess.played"), 20),
        (StatDef::counter("party.trivia"), 3),
    ])
    .await?;
    seed_stats(&app.pool, Slot::Maria, 1001, &[(
        StatDef::counter("party.trivia"),
        2,
    )])
    .await?;

    counting::settings::add_channel(&app.pool, Slot::Zayden, 7, 21, false, BY)
        .await?;
    counting::settings::update_rules(
        &app.pool,
        7,
        21,
        counting::settings::RulesPatch {
            global_listed: Some(true),
            ..counting::settings::RulesPatch::default()
        },
        BY,
    )
    .await?;
    seed_counts(&app.pool, (7, 21), 1000, 2500, 40).await?;
    sqlx::query!("UPDATE counting_channels SET idx = 1700 WHERE channel_id = 21")
        .execute(&app.pool)
        .await?;
    Ok(())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn every_provider_fills_the_same_table(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    seed_boards(&app).await.unwrap();
    app.discord.get("/guilds/7", &guild_json(7, 1));

    for (query, caption, columns, expected) in [
        (
            "board=gambling.coins",
            "Coins \u{b7} This server, page 1",
            vec!["Rank", "Member", "Coins"],
            row(1, "Member", PLACEHOLDER, "alice", &[("Coins", "1,234,567")]),
        ),
        (
            "board=gambling.coins&scope=global",
            "Coins \u{b7} Global, page 1",
            vec!["Rank", "Member", "Coins"],
            row(1, "Member", PLACEHOLDER, "bob", &[("Coins", "2,000,000")]),
        ),
        (
            "board=counting.users",
            "Top counters \u{b7} This server, page 1",
            vec!["Rank", "Member", "Counts"],
            row(1, "Member", PLACEHOLDER, "alice", &[("Counts", "2,500")]),
        ),
        (
            "board=counting.users&period=month",
            "Top counters \u{b7} This server \u{b7} This month, page 1",
            vec!["Rank", "Member", "Counts"],
            row(1, "Member", PLACEHOLDER, "alice", &[("Counts", "40")]),
        ),
        (
            "board=counting.high",
            "High scores \u{b7} This server, page 1",
            vec!["Rank", "Channel", "Count"],
            row(1, "Channel", "", "#chat", &[("Count", "1,700 (live)")]),
        ),
        (
            "board=counting.high&scope=global",
            "High scores \u{b7} Global, page 1",
            vec!["Rank", "Server", "Count"],
            row(1, "Server", "", "Guild 7", &[("Count", "1,700 (live)")]),
        ),
        (
            "board=arcade.pie",
            "Pie Catch \u{b7} This server, page 1",
            vec!["Rank", "Member", "Points", "Best"],
            row(1, "Member", PLACEHOLDER, "alice", &[
                ("Points", "4,200"),
                ("Best", "1,300"),
            ]),
        ),
        (
            "board=party.trivia&period=week",
            "Trivia \u{b7} This server \u{b7} This week, page 1",
            vec!["Rank", "Member", "Correct answers"],
            row(1, "Member", PLACEHOLDER, "alice", &[("Correct answers", "3")]),
        ),
        (
            "board=jellyfin.guess",
            "Guess the title \u{b7} This server, page 1",
            vec!["Rank", "Member", "Points", "Correct", "Played"],
            row(1, "Member", PLACEHOLDER, "alice", &[
                ("Points", "1,500"),
                ("Correct", "12"),
                ("Played", "20"),
            ]),
        ),
    ] {
        let html =
            app.page(&format!("/guild/7/leaderboards?{query}")).await.unwrap();
        let table = format!("{}{expected}", board_head(caption, &columns));
        assert!(
            canonical(&html).contains(&canonical(&table)),
            "{query}: {table}\n{html}"
        );
        let note =
            r#"<p class="field-hint">Solo and no-fail runs are not ranked</p>"#;
        assert_eq!(
            html.contains(note),
            query == "board=counting.high&scope=global",
            "{query}: {html}"
        );
    }

    let coins = app
        .page("/guild/7/leaderboards?board=gambling.gems&scope=global&page=2")
        .await
        .unwrap();
    let at = |query: &str| format!("/guild/7/leaderboards?board={query}");
    assert!(
        canonical(&coins).contains(&tabs("Board", "Gems", &[
            ("Coins", &at("gambling.coins&scope=global")),
            ("Gems", &at("gambling.gems&scope=global")),
            ("Eggplant", &at("gambling.eggplants&scope=global")),
            ("Lottery Ticket", &at("gambling.lottotickets&scope=global")),
            ("Higher or Lower", &at("gambling.higherlower&scope=global")),
        ])),
        "{coins}"
    );

    let trivia = app
        .page("/guild/7/leaderboards?board=party.trivia&period=month&page=3")
        .await
        .unwrap();
    assert!(
        canonical(&trivia).contains(&tabs("Period", "This month", &[
            ("All time", &at("party.trivia")),
            ("This week", &at("party.trivia&period=week")),
            ("This month", &at("party.trivia&period=month")),
        ])),
        "{trivia}"
    );
    assert!(!trivia.contains(r#"<nav aria-label="Scope">"#), "{trivia}");
    assert!(
        canonical(&trivia).contains(&canonical(&past_the_end(
            "/guild/7/leaderboards?board=party.trivia&amp;period=month"
        ))),
        "{trivia}"
    );

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_bot_tabs_switch_boards_and_a_bot_without_any_says_so(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness_with(pool.clone(), Some(MARIA_ID), |base| base).await.unwrap();
    let none = "No leaderboards here yet";

    let absent = app.page("/guild/7/leaderboards").await.unwrap();
    assert!(absent.contains(none), "{absent}");
    assert!(
        canonical(&absent).contains(&canonical(&format!(
            r#"<a href="/guild/7" class="{}">Server overview</a>"#,
            support::btn("primary")
        ))),
        "{absent}"
    );
    assert!(!absent.contains(r#"<nav aria-label="Leaderboard">"#), "{absent}");
    assert!(!absent.contains(r#"<nav aria-label="Bot">"#), "{absent}");

    seed_boards(&app).await.unwrap();
    let alone = app.page("/guild/7/leaderboards?bot=maria").await.unwrap();
    assert!(alone.contains(none), "{alone}");
    assert!(
        canonical(&alone).contains(&tabs("Bot", "Maria", &[(
            "Zayden",
            "/guild/7/leaderboards?board=levels.xp"
        )])),
        "{alone}"
    );
    let own = app.page("/guild/7/leaderboards").await.unwrap();
    assert!(!own.contains(r#"<nav aria-label="Bot">"#), "{own}");

    GuildPresence::joined(&pool, 7, MARIA_ID.cast_signed(), jiff::Timestamp::now())
        .await
        .unwrap();
    let links = [
        ("Zayden", "/guild/7/leaderboards?board=party.trivia"),
        ("Maria", "/guild/7/leaderboards?bot=maria&board=party.trivia"),
    ];
    let zayden = app.page("/guild/7/leaderboards?board=party.trivia").await.unwrap();
    assert!(canonical(&zayden).contains(&tabs("Bot", "Zayden", &links)), "{zayden}");
    assert!(zayden.contains("alice"), "{zayden}");
    let maria = app
        .page("/guild/7/leaderboards?bot=maria&board=party.trivia")
        .await
        .unwrap();
    let canonical_maria = canonical(&maria);
    assert!(canonical_maria.contains(&tabs("Bot", "Maria", &links)), "{maria}");
    assert!(
        canonical_maria.contains(&tabs("Leaderboard", "Trivia", &[(
            "Trivia",
            "/guild/7/leaderboards?bot=maria&board=party.trivia"
        )])),
        "{maria}"
    );
    assert!(
        canonical_maria.contains(&canonical(&row(
            1,
            "Member",
            PLACEHOLDER,
            "bob",
            &[("Correct answers", "2")]
        ))),
        "{maria}"
    );

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_pages_that_held_a_board_link_to_it(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness_with(pool.clone(), Some(MARIA_ID), |base| base).await.unwrap();
    seed_boards(&app).await.unwrap();
    app.mock_free_guild(7);
    GuildPresence::joined(&pool, 7, MARIA_ID.cast_signed(), jiff::Timestamp::now())
        .await
        .unwrap();

    for (page, query, label, board) in [
        ("levels", "?board=levels.xp", "See the levels leaderboard", "Levels"),
        ("party", "?board=party.trivia", "See the trivia leaderboard", "Trivia"),
        (
            "party?bot=maria",
            "?bot=maria&amp;board=party.trivia",
            "See the trivia leaderboard",
            "Trivia",
        ),
        (
            "counting",
            "?board=counting.users",
            "See the counting leaderboards",
            "Top counters",
        ),
        ("arcade", "?board=arcade.pie", "See the arcade leaderboards", "Pie Catch"),
    ] {
        let html = app.page(&format!("/guild/7/{page}")).await.unwrap();
        let href = format!("/guild/7/leaderboards{query}");
        assert!(
            html.contains(&format!(
                r#"<p class="field-hint"><a href="{href}">{label}</a></p>"#
            )),
            "{page}: {html}"
        );
        assert!(!html.contains(r#"data-label="Rank""#), "{page}: {html}");

        let linked = app.page(&href.replace("&amp;", "&")).await.unwrap();
        assert!(
            linked.contains(&format!("{board} \u{b7} This server, page 1"))
                || (board == "Levels"
                    && linked.contains("Nobody has earned XP yet.")),
            "{page}: {linked}"
        );
    }

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_old_levels_board_addresses_move_for_an_admin(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();

    for (query, target) in [
        ("scope=global&page=2", "&scope=global&page=2"),
        ("page=3", "&page=3"),
        ("page=x", ""),
        ("scope=guild", ""),
        ("scope=global&board=arcade.pie&bot=maria&period=week", "&scope=global"),
    ] {
        let path = format!("/guild/7/levels?{query}");
        let moved = app.get(&path, Some(ADMIN)).await.unwrap();
        assert_eq!(moved.status, StatusCode::PERMANENT_REDIRECT, "{path}");
        assert_eq!(
            moved.location,
            Some(format!("{LEVELS_BOARD}{target}")),
            "{path}"
        );

        assert!(login_redirect(&app.get(&path, None).await.unwrap()), "{path}");
        let member = app.get(&path, Some(MEMBER)).await.unwrap();
        assert_eq!(member.status, StatusCode::OK, "{path}");
        assert!(member.html.contains(FORBIDDEN), "{path}: {}", member.html);
    }

    let plain = app.page("/guild/7/levels?added=1").await.unwrap();
    assert!(plain.contains(&title(LEVELS_TITLE)), "{plain}");
    assert!(
        plain.contains(
            r#"<h1>Levels</h1><p class="page-lead">Members earn XP by chatting. Choose which channels don't count.</p>"#
        ),
        "{plain}"
    );

    app.pool.close().await;
}

const RR_LEAD: &str = r#"<p class="page-lead">Every message → emoji → role mapping in this server, in one place."#;
const EXTERNAL: &str = r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/></svg>"#;
const CHECK: &str = r#"<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 6 9 17l-5-5"/></svg>"#;
const EMPTY_FLASH: &str = r#"<div class="flash-region" role="status"></div>"#;

fn rr_row(
    channel: &str,
    emoji: &str,
    role: &str,
    link: &str,
    shown_emoji: &str,
    fields: [&str; 3],
) -> String {
    let [channel_id, message_id, emoji_value] = fields;
    let ghost = support::btn("ghost");
    let secondary = support::btn("secondary");
    let destructive = support::btn("destructive");
    format!(
        r#"<tr class="{ROW}" role="row"><th class="{TH}" scope="row" role="rowheader" data-label="Channel">{channel}</th><td class="{TD}" role="cell" data-label="Emoji">{emoji}</td><td class="{TD}" role="cell" data-label="Role">{role}</td><td class="{TD}" role="cell" data-label="Message"><a class="inline-flex items-center gap-1 min-h-(--target-min) text-[13px] text-text-2 hover:text-text" href="{link}" aria-label="Open in Discord: {shown_emoji} message in {channel}" rel="external noreferrer" target="_blank">Open in Discord{EXTERNAL}</a></td><td class="{TD}" role="cell" data-label="Action"><form method="post" action="{RR_REMOVE}" data-pending=""><input type="hidden" name="guild" value="7"><input type="hidden" name="channel_id" value="{channel_id}"><input type="hidden" name="message_id" value="{message_id}"><input type="hidden" name="emoji" value="{emoji_value}"><div class="confirm" data-confirm=""><button type="submit" class="{ghost}" aria-label="Remove the {shown_emoji} reaction role for {role}" data-confirm-trigger="">Remove</button><dialog class="dialog" aria-labelledby="tc-ID" aria-describedby="tc-ID" data-confirm-dialog=""><div class="dialog-panel"><h2 class="dialog-title" id="tc-ID">Remove the {shown_emoji} reaction role for {role}?</h2><p class="dialog-desc" id="tc-ID">Reactions already on the message stay, but they stop granting the role.</p><div class="dialog-actions"><button type="button" class="{secondary} max-md:flex-1" data-dialog-close="" autofocus="">Cancel</button><button type="submit" class="{destructive} max-md:flex-1">Remove reaction role</button></div></div></dialog></div></form></td></tr>"#
    )
}

/// The result line a section shows after a successful post.
fn flashed(message: &str) -> String {
    format!(
        r#"<div class="flash-region" role="status"><p class="flash flash-success" data-flash="">{CHECK}{FLASH_TEXT}{message}</span></p></div>"#
    )
}

const ERROR_ALERT: &str = "grid w-full grid-cols-[0_1fr] items-start gap-y-1 rounded-lg border bg-background px-4 py-3 text-sm has-[>svg]:grid-cols-[1rem_1fr] has-[>svg]:gap-x-3 [&amp;>svg]:size-4 [&amp;>svg]:translate-y-0.5 border-destructive/50 text-destructive";
const NEUTRAL_ALERT: &str = "grid w-full grid-cols-[0_1fr] items-start gap-y-1 rounded-lg border bg-background px-4 py-3 text-sm has-[>svg]:grid-cols-[1rem_1fr] has-[>svg]:gap-x-3 [&amp;>svg]:size-4 [&amp;>svg]:translate-y-0.5 border-border text-foreground";
const ALERT_TITLE: &str = r#"<p class="col-start-2 font-medium tracking-tight">"#;
const BADGE_OUTLINE: &str = "inline-flex w-fit shrink-0 items-center justify-center gap-1 rounded-md border px-2 py-0.5 text-xs font-medium whitespace-nowrap border-border text-foreground";

/// The reason at the top of form `form`, in canonical attribute order.
fn summary(form: &str, outcome: &str, message: &str) -> String {
    canonical(&format!(
        r#"<div class="{ERROR_ALERT} error" id="{form}-summary" role="alert" tabindex="-1" autofocus="">{ALERT_TITLE}{outcome}: {message}</p></div>"#
    ))
}

/// The start of `summary` up to its reason, in canonical attribute order.
fn summary_start(form: &str, outcome: &str) -> String {
    canonical(&format!(
        r#"<div class="{ERROR_ALERT} error" id="{form}-summary" role="alert" tabindex="-1" autofocus="">{ALERT_TITLE}{outcome}: "#
    ))
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_levels_page_excludes_and_restores_channels(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.guild_directory(7);

    let post = |action: &'static str, channel: &'static str| {
        let app = &app;
        async move {
            app.post(
                &format!("/guild/7/levels/{action}"),
                &[("guild", "7"), ("channel_id", channel)],
                Some(ADMIN),
            )
            .await
            .unwrap()
        }
    };

    let empty = app.page("/guild/7/levels").await.unwrap();
    assert!(empty.contains("No-XP channels"), "{empty}");
    assert!(empty.contains("Changes reach the bot within a minute."), "{empty}");

    let added = post("add-blocked-channel", "21").await;
    assert_eq!(added.status, StatusCode::SEE_OTHER);
    assert_eq!(added.location.as_deref(), Some("/guild/7/levels#no-xp-channels"));
    assert_eq!(levels::blocked::list(&pool, 7).await.unwrap(), [21]);
    let listed = app.follow(&added).await.unwrap();
    assert!(listed.html.contains("#chat"), "{}", listed.html);
    assert!(!listed.html.contains(r#"<option value="21">"#), "{}", listed.html);

    let again = post("add-blocked-channel", "21").await;
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        again.html.contains("That channel is already excluded."),
        "{}",
        again.html
    );

    let removed = post("remove-blocked-channel", "21").await;
    assert_eq!(removed.status, StatusCode::SEE_OTHER);
    assert_eq!(levels::blocked::list(&pool, 7).await.unwrap(), Vec::<i64>::new());

    let missing = post("remove-blocked-channel", "21").await;
    assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        missing.html.contains("That channel isn&#39;t excluded.")
            || missing.html.contains("That channel isn't excluded."),
        "{}",
        missing.html
    );

    let bogus = post("nope", "21").await;
    assert_eq!(bogus.status, StatusCode::NOT_FOUND);
}

const RR_ADD: &str = "/guild/7/reaction-roles/add";
const RR_REMOVE: &str = "/guild/7/reaction-roles/remove";
const RR_ENTRY: &str = r#"data-label="Channel" role="rowheader""#;

fn channel_head() -> String {
    format!(
        r#"<thead class="{THEAD}" role="rowgroup"><tr class="{ROW}" role="row"><th class="{TH}" scope="col" role="columnheader">Channel</th></tr></thead>"#
    )
}

fn channel_name_row(label: &str) -> String {
    format!(
        r#"<tr class="{ROW}" role="row"><th class="{TH}" scope="row" role="rowheader" data-label="Channel">{label}</th></tr>"#
    )
}

fn rr_table() -> String {
    format!(
        r#"<div class="w-full overflow-x-auto" data-slot="table"><table class="{TABLE}" role="table"><caption class="{CAPTION}">Reaction roles</caption><thead class="{THEAD}" role="rowgroup"><tr class="{ROW}" role="row"><th class="{TH}" scope="col" role="columnheader">Channel</th><th class="{TH}" scope="col" role="columnheader">Emoji</th><th class="{TH}" scope="col" role="columnheader">Role</th><th class="{TH}" scope="col" role="columnheader">Message</th><th class="{TH}" scope="col" role="columnheader">Action</th></tr></thead><tbody class="{TBODY}" role="rowgroup">"#
    )
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_reaction_role_page_lists_mappings_and_adds_and_removes_them(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.guild_directory(7);

    let empty = app.page("/guild/7/reaction-roles").await.unwrap();
    assert!(empty.contains(&title(REACTION_ROLES_TITLE)), "{empty}");
    assert!(empty.contains("<h1>Reaction roles</h1>"), "{empty}");
    assert!(empty.contains(RR_LEAD), "{empty}");
    assert!(
        empty.contains(&format!(
            r#"<section class="settings-section" id="add-reaction-role" aria-labelledby="add-reaction-role-title"><h2 class="label" id="add-reaction-role-title">Add a reaction role</h2><p class="page-lead">Leave the message ID blank and Zayden posts a new panel message in the chosen channel. Give an ID to attach the mapping to a message that already exists - several emoji can share one message.</p>{EMPTY_FLASH}<form method="post" action="{RR_ADD}" data-pending="" data-dirty-guard=""><input type="hidden" name="guild" value="7">"#
        )),
        "{empty}"
    );
    assert!(
        empty.contains(&format!(
            r#"<label class="field-label" for="add-reaction-role-channel-id">Channel</label>{SELECT_OPEN}"#
        )),
        "{empty}"
    );
    assert!(
        canonical(&empty).contains(&canonical(&format!(
            r#"<select class="{SELECT}" id="add-reaction-role-channel-id" name="channel_id" required="" aria-describedby="add-reaction-role-channel-id-help"><option value="" selected="">(not set)</option><option value="20"># rules</option><option value="21"># chat</option><option value="22"># bots</option></select>"#
        ))),
        "{empty}"
    );
    assert!(
        canonical(&empty).contains(&canonical(&format!(
            r#"<label class="field-label" for="add-reaction-role-message-id">Message ID</label><input class="{INPUT}" id="add-reaction-role-message-id" type="text" name="message_id" value="" inputmode="numeric" pattern="[0-9]*" autocomplete="off" aria-describedby="add-reaction-role-message-id-help"><p class="{FIELD_HELP}" id="add-reaction-role-message-id-help">Optional. Leave blank to post a new panel message.</p>"#
        ))),
        "{empty}"
    );
    assert!(
        canonical(&empty).contains(&canonical(&format!(
            r#"<label class="field-label" for="add-reaction-role-emoji">Emoji</label><input class="{INPUT}" id="add-reaction-role-emoji" type="text" name="emoji" value="" placeholder="✅ or <:name:id>" required="" autocomplete="off" aria-describedby="add-reaction-role-emoji-help">"#
        ))),
        "{empty}"
    );
    assert!(
        canonical(&empty).contains(&canonical(&format!(
            r#"<select class="{SELECT}" id="add-reaction-role-role-id" name="role_id" required="" aria-describedby="add-reaction-role-role-id-help"><option value="" selected="">(not set)</option><option value="31">@Mod</option><option value="30">@Member</option></select>"#
        ))),
        "{empty}"
    );
    assert!(
        empty.contains(&format!(
            r#"<p class="{FIELD_HELP}" id="add-reaction-role-role-id-help">Zayden's role must be above the roles it assigns. In Discord, drag it above them under Server Settings &gt; Roles.</p>"#
        )),
        "{empty}"
    );
    assert!(
        empty.contains(&format!(
            r#"<section class="settings-section" id="reaction-roles" aria-labelledby="reaction-roles-title"><h2 class="label" id="reaction-roles-title">Mappings</h2>{EMPTY_FLASH}<p class="page-lead">No reaction roles yet - add one above and Zayden will seed the reaction for members to click.</p></section>"#
        )),
        "{empty}"
    );
    assert!(
        empty.find("Add a reaction role").unwrap() < empty.find("Mappings").unwrap(),
        "{empty}"
    );
    assert!(!empty.contains("data-table"), "{empty}");
    assert!(!empty.contains(r#"role="alert""#), "{empty}");

    app.user_guilds
        .insert(
            41,
            Arc::from([guild(
                7,
                "Guild 7",
                Permissions::MANAGE_GUILD | Permissions::MANAGE_ROLES,
            )]),
        )
        .await;
    app.discord.get(
        "/guilds/7/roles",
        &list(&[
            role_json(7, "@everyone", 0),
            role_json(30, "Member", 1),
            role_json(31, "Mod", 2),
            role_json(32, "Boss", 5),
        ]),
    );
    app.mock_free_guild(7);
    app.mock_hierarchy(7, &["32"], &["32"]);
    app.discord.reply("POST", "/channels/20/messages", 200, &message_json(555, 20));
    app.discord.get("/channels/20/messages/555", &message_json(555, 20));
    app.discord.reply(
        "PUT",
        "/channels/20/messages/555/reactions/%E2%9C%85/@me",
        204,
        "",
    );
    app.discord.reply("PUT", "/channels/20/messages/555/reactions/a:5/@me", 204, "");
    app.discord.reply(
        "DELETE",
        "/channels/20/messages/555/reactions/%E2%9C%85",
        204,
        "",
    );

    let add = |message: &'static str, role: &'static str, emoji: &'static str| {
        let app = &app;
        async move {
            app.post(
                RR_ADD,
                &[
                    ("guild", "7"),
                    ("channel_id", "20"),
                    ("message_id", message),
                    ("role_id", role),
                    ("emoji", emoji),
                ],
                Some(ADMIN),
            )
            .await
            .unwrap()
        }
    };

    let unseeded = add("", "30", "\u{2705}").await;
    assert_eq!(unseeded.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        canonical(&unseeded.html)
            .contains(&summary_start("add-reaction-role", "Not added")),
        "{}",
        unseeded.html
    );
    assert!(
        unseeded.html.contains("reaction_roles_guild_id_fkey"),
        "{}",
        unseeded.html
    );
    assert!(unseeded.html.contains(&title(REACTION_ROLES_TITLE)));
    assert!(
        unseeded.html.contains(r#"<option value="20" selected="">"#),
        "{}",
        unseeded.html
    );
    assert!(
        canonical(&unseeded.html).contains(
            r#"name="emoji" placeholder="✅ or <:name:id>" required="" type="text" value="✅""#
        ),
        "{}",
        unseeded.html
    );
    assert!(unseeded.html.contains("No reaction roles yet"));
    assert!(
        !unseeded.html.contains("error running server function"),
        "{}",
        unseeded.html
    );
    assert_eq!(app.mappings(7).await.unwrap().len(), 0);

    app.seed_guild(7).await.unwrap();
    let created = add("", "30", "\u{2705}").await;
    assert_eq!(created.status, StatusCode::SEE_OTHER);
    assert_eq!(
        created.location.as_deref(),
        Some("/guild/7/reaction-roles#add-reaction-role")
    );
    assert_eq!(app.mappings(7).await.unwrap(), ["20/555/30/\u{2705}"]);
    assert_eq!(app.discord.count("POST", "/channels/20/messages"), 2);
    let saved = app.follow(&created).await.unwrap();
    assert_eq!(saved.status, StatusCode::OK);
    assert_eq!(app.discord.count("POST", "/channels/20/messages"), 2);
    assert!(
        saved.html.contains(&format!(
            r#"several emoji can share one message.</p>{}<form method="post" action="{RR_ADD}""#,
            flashed("Reaction role added.")
        )),
        "{}",
        saved.html
    );
    assert_eq!(count(&saved.html, "data-flash"), 1, "{}", saved.html);
    assert!(
        canonical(&saved.html).contains(&canonical(&rr_table())),
        "{}",
        saved.html
    );
    assert!(
        canonical(&saved.html).contains(&canonical(&rr_row(
            "#rules",
            r#"<span class="text-[20px] leading-none">✅</span>"#,
            "@Member",
            "https://discord.com/channels/7/20/555",
            "\u{2705}",
            ["20", "555", "\u{2705}"],
        ))),
        "{}",
        saved.html
    );
    let again = app.page("/guild/7/reaction-roles").await.unwrap();
    assert!(!again.contains("data-flash"), "{again}");

    let duplicate = add("555", "31", "\u{2705}").await;
    assert_eq!(duplicate.status, StatusCode::UNPROCESSABLE_ENTITY);
    let message = "that emoji is already mapped on that message";
    assert!(
        canonical(&duplicate.html).contains(&summary(
            "add-reaction-role",
            "Not added",
            message
        )),
        "{}",
        duplicate.html
    );
    assert!(
        canonical(&duplicate.html).contains(&canonical(&format!(
            r#"<input class="{INPUT}" id="add-reaction-role-emoji" type="text" name="emoji" value="✅" placeholder="✅ or <:name:id>" required="" autocomplete="off" aria-describedby="add-reaction-role-emoji-help add-reaction-role-emoji-error" aria-invalid="true"><p class="{FIELD_HELP}" id="add-reaction-role-emoji-help">"#
        ))),
        "{}",
        duplicate.html
    );
    assert!(
        duplicate.html.contains(&format!(
            r#"<p class="field-error" id="add-reaction-role-emoji-error">{message}</p>"#
        )),
        "{}",
        duplicate.html
    );
    assert_eq!(
        count(&canonical(&duplicate.html), RR_ENTRY),
        1,
        "{}",
        duplicate.html
    );

    let created = add("555", "31", "<:a:5>").await;
    assert_eq!(created.status, StatusCode::SEE_OTHER);
    let custom = app.follow(&created).await.unwrap();
    assert!(
        canonical(&custom.html).contains(&canonical(&format!(
            r#"<td class="{TD}" role="cell" data-label="Emoji"><span class="inline-grid place-items-center min-w-[24px] min-h-[24px] align-middle" role="img" aria-label=":a:" title=":a:"><object class="h-[24px]" data="https://cdn.discordapp.com/emojis/5.png?size=32" type="image/png" aria-hidden="true"><span class="inline-block py-0 px-2 border border-dashed border-line rounded-control text-[12px] leading-[22px] whitespace-nowrap text-text-2">:a:</span></object></span></td><td class="{TD}" role="cell" data-label="Role">@Mod</td>"#
        ))),
        "{}",
        custom.html
    );
    assert!(
        custom.html.contains("Remove the :a: reaction role for @Mod?"),
        "{}",
        custom.html
    );
    assert_eq!(count(&canonical(&custom.html), RR_ENTRY), 2, "{}", custom.html);

    app.seed_mapping(7, 99, 1, 98, "\u{1f3ae}").await.unwrap();
    let listed = app.page("/guild/7/reaction-roles").await.unwrap();
    assert_eq!(count(&canonical(&listed), RR_ENTRY), 3, "{listed}");
    assert!(
        canonical(&listed).contains(&canonical(&format!(
            r#"<th class="{TH}" scope="row" role="rowheader" data-label="Channel">#unknown (99)</th>"#
        ))),
        "{listed}"
    );
    assert!(
        listed.contains("@unknown (98)") && count(&listed, "Role not found") == 1,
        "{listed}"
    );
    assert!(!listed.contains("Not granted"), "{listed}");

    app.discord.get(
        "/guilds/7/roles",
        &list(&[
            role_json(7, "@everyone", 0),
            role_json(30, "Member", 1),
            role_json(31, "Mod", 2),
            role_json(32, "Boss", 5),
            role_with(33, "Elevated", false, "268435456"),
        ]),
    );
    app.seed_mapping(7, 20, 2, 33, "\u{1f525}").await.unwrap();
    let flagged = app.page("/guild/7/reaction-roles").await.unwrap();
    assert!(
        flagged.contains("@Elevated")
            && count(&flagged, "Not granted: this role has elevated permissions")
                == 1,
        "{flagged}"
    );
    assert!(!flagged.contains(r#"<option value="33">"#), "{flagged}");
    app.post(
        RR_REMOVE,
        &[
            ("guild", "7"),
            ("channel_id", "20"),
            ("message_id", "2"),
            ("emoji", "\u{1f525}"),
        ],
        Some(ADMIN),
    )
    .await
    .unwrap();
    assert_eq!(app.mappings(7).await.unwrap().len(), 3);
    assert!(!listed.contains(r#"role="alert""#), "{listed}");

    let remove =
        |channel: &'static str, message: &'static str, emoji: &'static str| {
            let app = &app;
            async move {
                app.post(
                    RR_REMOVE,
                    &[
                        ("guild", "7"),
                        ("channel_id", channel),
                        ("message_id", message),
                        ("emoji", emoji),
                    ],
                    Some(ADMIN),
                )
                .await
                .unwrap()
            }
        };
    let done = remove("20", "555", "\u{2705}").await;
    assert_eq!(done.status, StatusCode::SEE_OTHER);
    assert_eq!(
        done.location.as_deref(),
        Some("/guild/7/reaction-roles#reaction-roles")
    );
    assert_eq!(app.mappings(7).await.unwrap().len(), 2);
    let removed = app.follow(&done).await.unwrap();
    assert_eq!(removed.status, StatusCode::OK);
    assert!(
        canonical(&removed.html).contains(&canonical(&format!(
            r#"<h2 class="label" id="reaction-roles-title">Mappings</h2>{}{}"#,
            flashed("Reaction role removed."),
            rr_table()
        ))),
        "{}",
        removed.html
    );
    assert_eq!(app.discord.count("DELETE", "/channels/20/messages/555/"), 1);

    for query in ["added=1", "removed=1", "added=1&removed=1", "other=1"] {
        let reply = app
            .get(&format!("/guild/7/reaction-roles?{query}"), Some(ADMIN))
            .await
            .unwrap();
        assert_eq!(reply.status, StatusCode::OK, "{query}");
        assert!(!reply.html.contains("data-flash"), "{query}");
    }

    let invalid = remove("x", "555", "\u{2705}").await;
    assert_eq!(invalid.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        canonical(&invalid.html).contains(&summary(
            "remove-reaction-role",
            "Not removed",
            "invalid channel"
        )),
        "{}",
        invalid.html
    );
    assert_eq!(count(&invalid.html, r#"role="alert""#), 1, "{}", invalid.html);
    assert!(invalid.html.contains(&title(REACTION_ROLES_TITLE)));

    let invalid = add("", "", "\u{2705}").await;
    assert!(
        canonical(&invalid.html).contains(&summary(
            "add-reaction-role",
            "Not added",
            "invalid role"
        )),
        "{}",
        invalid.html
    );

    let writes = |app: &Harness| {
        ["POST", "PUT", "DELETE"].map(|method| app.discord.count(method, "/"))
    };
    let sent = writes(&app);
    let missing = app
        .post(
            RR_ADD,
            &[
                ("guild", "7"),
                ("channel_id", "20"),
                ("message_id", ""),
                ("emoji", "x"),
            ],
            Some(ADMIN),
        )
        .await
        .unwrap();
    assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        canonical(&missing.html).contains(&summary(
            "add-reaction-role",
            "Not added",
            "missing field `role_id`"
        )),
        "{}",
        missing.html
    );
    assert!(
        missing.html.contains(r#"<p class="field-error" id="add-reaction-role-role-id-error">missing field `role_id`</p>"#),
        "{}",
        missing.html
    );
    let unknown = app
        .post(
            RR_REMOVE,
            &[
                ("guild", "7"),
                ("channel_id", "20"),
                ("message_id", "1"),
                ("emoji", "x"),
                ("extra", "1"),
            ],
            Some(ADMIN),
        )
        .await
        .unwrap();
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        unknown.html.contains("Not removed: unknown field `extra`"),
        "{}",
        unknown.html
    );
    let aimed = app
        .post(
            RR_REMOVE,
            &[
                ("guild", "11"),
                ("channel_id", "99"),
                ("message_id", "1"),
                ("emoji", "\u{1f3ae}"),
            ],
            Some(ADMIN),
        )
        .await
        .unwrap();
    assert_eq!(aimed.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        aimed.html.contains("Not removed: the form's guild is not the page's guild"),
        "{}",
        aimed.html
    );
    assert_eq!(app.mappings(7).await.unwrap().len(), 2);
    assert_eq!(writes(&app), sent);

    let unknown_action = app
        .post("/guild/7/reaction-roles/purge", &[("guild", "7")], Some(ADMIN))
        .await
        .unwrap();
    assert_eq!(unknown_action.status, StatusCode::NOT_FOUND);

    let signed_out = app.post(RR_ADD, &[("guild", "7")], None).await.unwrap();
    assert!(login_redirect(&signed_out));
    assert!(login_redirect(
        &app.get("/guild/7/reaction-roles", None).await.unwrap()
    ));

    let member = app.get("/guild/7/reaction-roles", Some(MEMBER)).await.unwrap();
    assert_eq!(member.status, StatusCode::OK);
    assert!(
        member
            .html
            .contains(&load_error("Couldn't load the reaction roles", FORBIDDEN)),
        "{}",
        member.html
    );
    assert!(!member.html.contains("Add a reaction role"), "{}", member.html);
    let refused = app
        .post(
            RR_REMOVE,
            &[
                ("guild", "7"),
                ("channel_id", "99"),
                ("message_id", "1"),
                ("emoji", "\u{1f3ae}"),
            ],
            Some(MEMBER),
        )
        .await
        .unwrap();
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        canonical(&refused.html).contains(&summary(
            "page",
            "Not saved",
            "you need Manage Server in this server to change this"
        )),
        "{}",
        refused.html
    );
    assert!(
        refused
            .html
            .contains(&load_error("Couldn't load the reaction roles", FORBIDDEN)),
        "{}",
        refused.html
    );
    assert_eq!(app.mappings(7).await.unwrap().len(), 2);

    app.pool.close().await;
}

const GR: &str = "/guild/7/greetings";

fn action(name: &str) -> String {
    format!("{GR}/{name}")
}

const CHANNEL_SELECT_OPTIONS: &str = "<option value=\"\" selected=\"\">(not set)</option><option value=\"23\">\u{25b8} Lounge</option><option value=\"20\"># rules</option><option value=\"21\"># chat</option><option value=\"22\"># bots</option>";
const LEGEND_LIST: &str = r#"<ul class="placeholder-legend"><li><code>{user}</code> - mentions the person being greeted, or the sender when the command is run without a user.</li><li><code>{author}</code> - mentions whoever ran the command.</li><li><code>{partner}</code> - mentions the greeted person's partners in this server. The line is left out if they have none or keep their family private.</li><li><code>{level}</code> - the greeted person's level in this server. The line is left out if they have none or keep it private.</li></ul>"#;
fn see_plans() -> String {
    format!(
        r#"<p class="flex flex-wrap items-center gap-2 m-0 text-[13px] text-text-2"><span class="{BADGE_OUTLINE}">Pro</span><span>On Pro these floors drop to 3s and 1s.</span><a class="inline-flex items-center min-h-(--target-min) max-md:min-h-(--row-h)" href="/upgrade">See plans</a></p>"#
    )
}
const GOOD_WORKS_LEAD: &str = "<h2 class=\"label\" id=\"good-channels-title\">Where /good works</h2><p class=\"page-lead\">With nothing listed, <code>/good</code> works in every channel. Add one or more and Discord hides the command everywhere else - it never even shows up in the picker. Adding a category covers every channel inside it.</p><p class=\"page-lead\">This writes the same command permissions as Discord's own Server Settings \u{2192} Integrations panel, so changes made either way show up in both.</p>";
const NO_IMAGES: &str = r#"<p class="page-lead">No images yet - the command replies with just the message until you add one.</p>"#;
const NOT_SYNCED_HEADER: &str = r#"<p class="field-hint">Not synced yet: this module's state appears once the bot is in the server and has synced its commands.</p></div><div class="flex flex-wrap items-center gap-2"><span class="inline-flex items-center gap-2 whitespace-nowrap"><span class="lamp-sync inline-block w-[10px] h-[10px] shrink-0 box-border rounded-(--radius-full)" aria-hidden="true"></span><span class="lamp-text">Not synced</span></span></div></div>"#;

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

/// The `value` attribute of the input with id `id`.
fn value<'a>(html: &'a str, id: &str) -> Option<&'a str> {
    element(html, "input", id)?
        .split_once(r#" value=""#)
        .and_then(|(_, rest)| rest.split_once('"'))
        .map(|(value, _)| value)
}

/// The inline error of field `id`.
fn field_error<'a>(html: &'a str, id: &str) -> Option<&'a str> {
    let (_, rest) =
        html.split_once(&format!(r#"<p class="field-error" id="{id}-error">"#))?;
    rest.split_once("</p>").map(|(text, _)| text)
}

/// The result line in the save bar of the form in section `section`.
fn bar_flash<'a>(html: &'a str, section: &str) -> Option<&'a str> {
    let section = element(html, "section", section)?;
    let (_, bar) = section.split_once(r#"<div class="save-bar""#)?;
    let (_, rest) = bar.split_once(FLASH_TEXT)?;
    rest.split_once("</span>").map(|(text, _)| text)
}

/// The result line of section `section` outside a save bar.
fn section_flash<'a>(html: &'a str, section: &str) -> Option<&'a str> {
    let section = element(html, "section", section)?;
    let (_, region) =
        section.split_once(r#"<div class="flash-region" role="status">"#)?;
    let (_, rest) = region.split_once(FLASH_TEXT)?;
    rest.split_once("</span>").map(|(text, _)| text)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_greetings_page_renders_every_section_for_a_member_admin(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);

    let html = app.page(GR).await.unwrap();
    assert!(html.contains(&title(GREETINGS_TITLE)), "{html}");
    assert!(
        html.contains(&format!(
            r#"<div class="page-header"><div><h1>Greetings</h1><p class="page-lead">What Zayden posts for <code>/good morning</code> and <code>/good night</code>. Each subcommand replies with one image picked at random from its list, plus the message below if you set one.</p>{NOT_SYNCED_HEADER}"#
        )),
        "{html}"
    );
    assert!(!html.contains(r#"role="switch""#), "{html}");
    assert!(
        html.contains(&format!(
            r#"<section class="settings-section" id="greeting-messages" aria-labelledby="greeting-messages-title"><h2 class="label" id="greeting-messages-title">Messages</h2><form method="post" action="{}" data-pending="" data-dirty-guard=""><input type="hidden" name="guild" value="7">"#,
            action("save-messages")
        )),
        "{html}"
    );
    assert!(
        canonical(&html).contains(&canonical(&format!(
            r#"<label class="field-label" for="greeting-messages-morning-message">Good morning message</label><input class="{INPUT}" id="greeting-messages-morning-message" type="text" name="morning_message" value="" autocomplete="off" aria-describedby="greeting-messages-morning-message-help"><p class="{FIELD_HELP}" id="greeting-messages-morning-message-help">Up to 1500 characters. Leave blank to post just the image.</p>"#
        ))),
        "{html}"
    );
    assert_eq!(value(&html, "greeting-messages-night-message"), Some(""));
    assert!(
        html.contains(&format!(
            r#"{LEGEND_LIST}<div class="save-bar" data-save-bar="">"#
        )),
        "{html}"
    );
    assert!(
        html.contains(&format!(
            r#"{GOOD_WORKS_LEAD}<div class="flash-region" role="status"></div><p class="page-lead">No channels listed: <code>/good</code> works everywhere.</p><form method="post" action="{}" data-pending="" data-dirty-guard=""><input type="hidden" name="guild" value="7"><div class="field-row"><label class="field-label" for="add-good-channel-channel-id">Allow a channel</label>{SELECT_OPEN}"#,
            action("add-channel")
        )),
        "{html}"
    );
    assert!(
        canonical(&html).contains(&canonical(&format!(
            r#"<select class="{SELECT}" id="add-good-channel-channel-id" name="channel_id" required="" aria-describedby="add-good-channel-channel-id-help">{CHANNEL_SELECT_OPTIONS}</select>"#
        ))),
        "{html}"
    );
    assert!(
        canonical(&html).contains(&canonical(&format!(
            r#"<input class="{INPUT}" id="greeting-cooldowns-user-cooldown" type="number" name="user_cooldown" value="15" min="15" max="86400" step="1" autocomplete="off" aria-describedby="greeting-cooldowns-user-cooldown-help"><p class="{FIELD_HELP}" id="greeting-cooldowns-user-cooldown-help">In seconds: at least 15 on the Free plan, at most 86400. Leave blank for the minimum.</p>"#
        ))),
        "{html}"
    );
    assert!(
        canonical(&html).contains(&canonical(&format!(
            r#"<input class="{INPUT}" id="greeting-cooldowns-guild-cooldown" type="number" name="guild_cooldown" value="3" min="3" max="86400" step="1" autocomplete="off" aria-describedby="greeting-cooldowns-guild-cooldown-help"><p class="{FIELD_HELP}" id="greeting-cooldowns-guild-cooldown-help">In seconds: at least 3 on the Free plan, at most 86400. Leave blank for the minimum.</p>"#
        ))),
        "{html}"
    );
    assert!(
        canonical(&html).contains(&canonical(&format!(
            r#"{}<div class="save-bar" data-save-bar="">"#,
            see_plans()
        ))),
        "{html}"
    );
    for kind in ["morning", "night"] {
        assert!(
            canonical(&html).contains(&canonical(&format!(
                r#"<span class="mono">0 of 50</span></h3><form method="post" action="{}" data-pending="" data-dirty-guard=""><input type="hidden" name="guild" value="7"><input type="hidden" name="kind" value="{kind}"><div class="field-row"><label class="field-label" for="add-{kind}-image-url">Image link</label><input class="{INPUT}" id="add-{kind}-image-url" type="url" name="url" value="" pattern="https://.*" placeholder="https://example.com/sunrise.gif" required="" maxlength="2048" autocomplete="off" aria-describedby="add-{kind}-image-url-help">"#,
                action("add-image")
            ))),
            "{kind}: {html}"
        );
    }
    assert_eq!(count(&html, NO_IMAGES), 2, "{html}");
    assert_eq!(count(&html, r#"role="alert""#), 0, "{html}");
    assert_eq!(count(&html, "data-flash"), 0, "{html}");

    assert_eq!(app.app.entitlements.guild_tier(7).await, Tier::Free);

    for query in ["channel_added=1", "channel_removed=1", "image_added=1", "saved=1"]
    {
        let page = app.page(&format!("/guild/7/greetings?{query}")).await.unwrap();
        assert_eq!(count(&page, "data-flash"), 0, "{query}");
    }

    app.mock_free_guild(12);
    app.guild_directory(12);
    app.app
        .entitlements
        .grant(EntitlementScope::Guild(12), Tier::Pro, "test", "pro-12", None)
        .await
        .unwrap();
    assert_eq!(app.app.entitlements.guild_tier(12).await, Tier::Pro);
    let pro = app.page("/guild/12/greetings").await.unwrap();
    assert!(pro.contains("In seconds: at least 3 on the Pro plan"), "{pro}");
    assert!(pro.contains("In seconds: at least 1 on the Pro plan"), "{pro}");
    let sorted = canonical(&pro);
    assert!(
        sorted.contains(
            r#"min="3" name="user_cooldown" step="1" type="number" value="15""#
        ),
        "{pro}"
    );
    assert!(
        sorted.contains(
            r#"min="1" name="guild_cooldown" step="1" type="number" value="3""#
        ),
        "{pro}"
    );
    assert!(!pro.contains("See plans"), "{pro}");
    assert!(!pro.contains("these floors drop"), "{pro}");
    let below = app
        .post(
            "/guild/12/greetings/save-cooldowns",
            &[("guild", "12"), ("user_cooldown", "2"), ("guild_cooldown", "1")],
            Some(ADMIN),
        )
        .await
        .unwrap();
    assert_eq!(below.status, StatusCode::UNPROCESSABLE_ENTITY);
    let floor = "On the Pro plan the per-member cooldown can't go below 3s. That is as low as this command goes.";
    assert!(
        canonical(&below.html).contains(&summary(
            "greeting-cooldowns",
            "Not saved",
            floor
        )),
        "{}",
        below.html
    );
    assert_eq!(
        field_error(&below.html, "greeting-cooldowns-user-cooldown"),
        Some(floor)
    );

    app.discord.reply(
        "GET",
        &format!("/applications/{APP_ID}/guilds/7/commands"),
        500,
        "{}",
    );
    let unknown = app.page(GR).await.unwrap();
    assert!(
        unknown.contains(&format!(
            r#"<div class="{NEUTRAL_ALERT} warning">{ALERT_TITLE}Discord didn't report which channels <code>/good</code> is allowed in, so its restrictions can't be shown or changed right now.</p></div></section>"#
        )),
        "{unknown}"
    );
    assert!(!unknown.contains("With nothing listed"), "{unknown}");
    assert!(!unknown.contains(&action("add-channel")), "{unknown}");
    assert!(
        unknown.contains("This writes the same command permissions"),
        "{unknown}"
    );

    let member = app.get(GR, Some(MEMBER)).await.unwrap();
    assert_eq!(member.status, StatusCode::OK);
    assert!(
        member.html.contains(&load_error("Couldn't load the greetings", FORBIDDEN)),
        "{}",
        member.html
    );
    assert!(!member.html.contains("greeting-messages"), "{}", member.html);
    assert!(login_redirect(&app.get(GR, None).await.unwrap()));
    let malformed = app.get("/guild/abc/greetings", Some(ADMIN)).await.unwrap();
    assert!(
        malformed
            .html
            .contains(&load_error("Couldn't load the greetings", NOT_A_SERVER)),
        "{}",
        malformed.html
    );

    app.pool.close().await;
}

async fn submit(
    app: &Harness,
    name: &str,
    fields: Vec<(&str, &str)>,
) -> TestResult<Answer> {
    let mut all = vec![("guild", "7")];
    all.extend(fields);
    app.post(&action(name), &all, Some(ADMIN)).await
}

fn image_card(url: &str, id: &str, host: &str, noun: &str) -> String {
    let ghost = support::btn("ghost");
    format!(
        r#"<li class="greet-card"><div class="relative grid place-items-center h-[9rem] overflow-hidden rounded-panel bg-surface-2" role="img" aria-label="Image from {host}"><span class="py-0 px-3 text-[12px] text-center text-text-2 wrap-anywhere" aria-hidden="true">{host}</span><img class="greet-thumb-img" src="{url}" alt="" aria-hidden="true" loading="lazy" data-host="{host}"></div><a class="block truncate leading-(--target-min) max-md:leading-(--row-h) text-[12px] text-text-2 hover:text-text" href="{url}" rel="external noreferrer" target="_blank" title="{url}">{url}</a><form class="self-start" method="post" action="{}" data-pending=""><input type="hidden" name="guild" value="7"><input type="hidden" name="id" value="{id}"><div class="confirm" data-confirm=""><button type="submit" class="{ghost}" aria-label="Remove {noun} image {url}" data-confirm-trigger="">Remove</button><dialog class="dialog" aria-labelledby="tc-ID" aria-describedby="tc-ID" data-confirm-dialog=""><div class="dialog-panel"><h2 class="dialog-title" id="tc-ID">Remove this {noun} image from {host}?</h2><p class="dialog-desc" id="tc-ID">{url}</p>"#,
        action("remove-image")
    )
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_greetings_saves_redirect_with_their_result_or_rerender_with_the_reason(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);

    let saved = submit(&app, "save-messages", vec![
        ("morning_message", "  Good morning {user}!  "),
        ("night_message", "Night, {author}"),
    ])
    .await
    .unwrap();
    assert_eq!(saved.status, StatusCode::SEE_OTHER);
    assert_eq!(
        saved.location.as_deref(),
        Some("/guild/7/greetings#greeting-messages")
    );
    let page = app.follow(&saved).await.unwrap();
    assert!(page.html.contains(&title(GREETINGS_TITLE)), "{}", page.html);
    assert_eq!(
        bar_flash(&page.html, "greeting-messages"),
        Some("Greeting messages saved.")
    );
    assert_eq!(count(&page.html, "data-flash"), 1, "{}", page.html);
    assert_eq!(
        value(&page.html, "greeting-messages-morning-message"),
        Some("Good morning {user}!")
    );
    assert_eq!(
        value(&page.html, "greeting-messages-night-message"),
        Some("Night, {author}")
    );
    assert_eq!(count(&page.html, r#"role="alert""#), 0, "{}", page.html);

    let too_long = "x".repeat(1501);
    let refused = submit(&app, "save-messages", vec![
        ("morning_message", &too_long),
        ("night_message", "kept?"),
    ])
    .await
    .unwrap();
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.html.contains(&title(GREETINGS_TITLE)), "{}", refused.html);
    assert!(
        canonical(&refused.html).contains(&summary(
            "greeting-messages",
            "Not saved",
            "Greeting messages are limited to 1500 characters so the reply still fits once mentions are filled in."
        )),
        "{}",
        refused.html
    );
    assert_eq!(
        value(&refused.html, "greeting-messages-morning-message"),
        Some(too_long.as_str())
    );
    assert_eq!(
        value(&refused.html, "greeting-messages-night-message"),
        Some("kept?")
    );

    let cooldowns = submit(&app, "save-cooldowns", vec![
        ("user_cooldown", "30"),
        ("guild_cooldown", " 10 "),
    ])
    .await
    .unwrap();
    assert_eq!(cooldowns.status, StatusCode::SEE_OTHER);
    assert_eq!(
        cooldowns.location.as_deref(),
        Some("/guild/7/greetings#greeting-cooldowns")
    );
    let page = app.follow(&cooldowns).await.unwrap();
    assert_eq!(
        bar_flash(&page.html, "greeting-cooldowns"),
        Some("Cooldowns saved.")
    );
    assert_eq!(value(&page.html, "greeting-cooldowns-user-cooldown"), Some("30"));
    assert_eq!(value(&page.html, "greeting-cooldowns-guild-cooldown"), Some("10"));
    assert!(
        canonical(&page.html).contains(&canonical(&see_plans())),
        "{}",
        page.html
    );

    let below = submit(&app, "save-cooldowns", vec![
        ("user_cooldown", "5"),
        ("guild_cooldown", ""),
    ])
    .await
    .unwrap();
    assert_eq!(below.status, StatusCode::UNPROCESSABLE_ENTITY);
    let floor = "On the Free plan the per-member cooldown can't go below 15s. Pro servers can go as low as 3s.";
    assert!(
        canonical(&below.html).contains(&summary(
            "greeting-cooldowns",
            "Not saved",
            floor
        )),
        "{}",
        below.html
    );
    assert_eq!(
        field_error(&below.html, "greeting-cooldowns-user-cooldown"),
        Some(floor)
    );
    assert_eq!(value(&below.html, "greeting-cooldowns-user-cooldown"), Some("5"));
    assert_eq!(value(&below.html, "greeting-cooldowns-guild-cooldown"), Some(""));
    let junk = submit(&app, "save-cooldowns", vec![
        ("user_cooldown", "abc"),
        ("guild_cooldown", "3"),
    ])
    .await
    .unwrap();
    assert!(
        canonical(&junk.html).contains(&summary(
            "greeting-cooldowns",
            "Not saved",
            "`abc` isn't a usable cooldown. Enter a whole number of seconds between 0 and 86400."
        )),
        "{}",
        junk.html
    );

    let first = "https://example.com/a.gif";
    let created =
        submit(&app, "add-image", vec![("kind", "morning"), ("url", first)])
            .await
            .unwrap();
    assert_eq!(created.status, StatusCode::SEE_OTHER);
    assert_eq!(
        created.location.as_deref(),
        Some("/guild/7/greetings#greeting-images")
    );
    let added = app.follow(&created).await.unwrap();
    assert_eq!(added.status, StatusCode::OK);
    assert_eq!(app.images(7, "morning").await.unwrap(), [first]);
    assert_eq!(section_flash(&added.html, "greeting-images"), Some("Image added."));
    let id =
        attribute_after(&added.html, r#"<input type="hidden" name="id" value=""#)
            .expect("image id")
            .to_owned();
    assert!(
        added.html.contains(&format!(
            r#"<ul class="{IMAGE_GRID}" aria-labelledby="morning-images-title">{}"#,
            image_card(first, &id, "example.com", "good morning")
        )),
        "{}",
        added.html
    );
    assert!(
        added
            .html
            .contains(r#"Good morning images <span class="mono">1 of 50</span>"#)
    );
    assert_eq!(count(&added.html, NO_IMAGES), 1, "{}", added.html);
    assert_eq!(count(&added.html, IMAGE_GRID), 1, "{}", added.html);

    let duplicate =
        submit(&app, "add-image", vec![("kind", "morning"), ("url", first)])
            .await
            .unwrap();
    assert_eq!(duplicate.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        canonical(&duplicate.html).contains(&summary(
            "add-morning-image",
            "Not added",
            "That image link is already in the list."
        )),
        "{}",
        duplicate.html
    );
    let insecure = submit(&app, "add-image", vec![
        ("kind", "night"),
        ("url", "http://example.com/a.gif"),
    ])
    .await
    .unwrap();
    assert!(
        canonical(&insecure.html).contains(&summary(
            "add-night-image",
            "Not added",
            "`http://example.com/a.gif` isn't a usable image link. Links must start with `https://`."
        )),
        "{}",
        insecure.html
    );
    let unknown_kind =
        submit(&app, "add-image", vec![("kind", "noon"), ("url", first)])
            .await
            .unwrap();
    assert!(
        canonical(&unknown_kind.html).contains(&summary(
            "add-morning-image",
            "Not added",
            "Unknown greeting type `noon`."
        )),
        "{}",
        unknown_kind.html
    );
    assert_eq!(app.images(7, "night").await.unwrap().len(), 0);

    let missing =
        submit(&app, "remove-image", vec![("id", "999999")]).await.unwrap();
    assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        canonical(&missing.html).contains(&summary(
            "remove-greeting-image",
            "Not removed",
            "that image is not in this server's list"
        )),
        "{}",
        missing.html
    );
    let done = submit(&app, "remove-image", vec![("id", &id)]).await.unwrap();
    assert_eq!(done.status, StatusCode::SEE_OTHER);
    assert_eq!(done.location.as_deref(), Some("/guild/7/greetings#greeting-images"));
    let removed = app.follow(&done).await.unwrap();
    assert_eq!(removed.status, StatusCode::OK);
    assert_eq!(app.images(7, "morning").await.unwrap().len(), 0);
    assert_eq!(
        section_flash(&removed.html, "greeting-images"),
        Some("Image removed.")
    );
    assert_eq!(count(&removed.html, NO_IMAGES), 2, "{}", removed.html);

    let unregistered =
        submit(&app, "add-channel", vec![("channel_id", "20")]).await.unwrap();
    assert_eq!(unregistered.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        canonical(&unregistered.html).contains(&summary(
            "add-good-channel",
            "Not added",
            "/good isn't registered for this server yet"
        )),
        "{}",
        unregistered.html
    );
    let foreign =
        submit(&app, "add-channel", vec![("channel_id", "99")]).await.unwrap();
    assert!(
        foreign.html.contains("Not added: that channel is not in this server"),
        "{}",
        foreign.html
    );
    let removed =
        submit(&app, "remove-channel", vec![("channel_id", "20")]).await.unwrap();
    assert!(
        canonical(&removed.html).contains(&summary(
            "remove-good-channel",
            "Not removed",
            "/good isn't registered for this server yet"
        )),
        "{}",
        removed.html
    );

    let writes = |app: &Harness| {
        ["POST", "PUT", "DELETE"].map(|method| app.discord.count(method, "/"))
    };
    let sent = writes(&app);
    let missing = app
        .post(
            &action("save-messages"),
            &[("guild", "7"), ("morning_message", "x")],
            Some(ADMIN),
        )
        .await
        .unwrap();
    assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        canonical(&missing.html).contains(&summary(
            "greeting-messages",
            "Not saved",
            "missing field `night_message`"
        )),
        "{}",
        missing.html
    );
    assert_eq!(
        field_error(&missing.html, "greeting-messages-night-message"),
        Some("missing field `night_message`")
    );
    let aimed = app
        .post(&action("remove-image"), &[("guild", "11"), ("id", &id)], Some(ADMIN))
        .await
        .unwrap();
    assert_eq!(aimed.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(writes(&app), sent);

    let unknown_action =
        app.post(&action("reset"), &[("guild", "7")], Some(ADMIN)).await.unwrap();
    assert_eq!(unknown_action.status, StatusCode::NOT_FOUND);
    let signed_out =
        app.post(&action("save-messages"), &[("guild", "7")], None).await.unwrap();
    assert!(login_redirect(&signed_out));
    let member = app
        .post(
            &action("add-image"),
            &[("guild", "7"), ("kind", "morning"), ("url", first)],
            Some(MEMBER),
        )
        .await
        .unwrap();
    assert_eq!(member.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        member.html.contains(&load_error("Couldn't load the greetings", FORBIDDEN)),
        "{}",
        member.html
    );
    assert_eq!(app.images(7, "morning").await.unwrap().len(), 0);

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_greetings_header_switch_turns_the_module_on_and_off(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);
    app.app.modules.set(7, Slot::Zayden, "greetings", true).await.unwrap();
    assert_eq!(
        app.app
            .modules
            .states(7, Slot::Zayden)
            .await
            .unwrap()
            .get("greetings")
            .copied(),
        Some(true)
    );

    let html = app.page(GR).await.unwrap();
    assert!(
        html.contains(&format!(
            r#"<form class="flex flex-wrap items-center gap-2" method="post" action="{}" data-pending=""><input type="hidden" name="guild" value="7"><span class="inline-flex items-center gap-2 whitespace-nowrap"><span class="lamp-on inline-block w-[10px] h-[10px] shrink-0 box-border rounded-(--radius-full)" aria-hidden="true"></span><span class="lamp-text" data-pending-text="Saving…">On</span></span><button type="submit" class="switch" role="switch" aria-checked="true" aria-label="Greetings module" name="enabled" value="false">"#,
            action("module")
        )),
        "{html}"
    );
    assert!(!html.contains("Not synced"), "{html}");

    let off = submit(&app, "module", vec![("enabled", "false")]).await.unwrap();
    assert_eq!(off.status, StatusCode::SEE_OTHER);
    assert_eq!(off.location.as_deref(), Some(GR));
    assert_eq!(
        app.app
            .modules
            .states(7, Slot::Zayden)
            .await
            .unwrap()
            .get("greetings")
            .copied(),
        Some(false)
    );
    let page = app.follow(&off).await.unwrap();
    assert!(
        page.html.contains(&format!(
            r#"</div><div class="flash-region" role="status"><p class="flash flash-success" data-flash="">{CHECK}{FLASH_TEXT}Greetings turned off.</span></p></div><section class="settings-section" id="greeting-messages""#
        )),
        "{}",
        page.html
    );
    assert!(page.html.contains(r#"aria-checked="false" aria-label="Greetings module" name="enabled" value="true""#), "{}", page.html);

    let refused = submit(&app, "module", vec![("enabled", "maybe")]).await.unwrap();
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        canonical(&refused.html).contains(&canonical(&format!(
            r#"<div class="{ERROR_ALERT} error" role="alert">{ALERT_TITLE}Not changed: invalid value for `enabled`</p></div>"#
        ))),
        "{}",
        refused.html
    );
    assert!(refused.html.contains(&title(GREETINGS_TITLE)), "{}", refused.html);
    assert_eq!(
        app.app
            .modules
            .states(7, Slot::Zayden)
            .await
            .unwrap()
            .get("greetings")
            .copied(),
        Some(false)
    );

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_refused_greetings_save_keeps_what_was_typed_in_its_own_form_only(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);

    let low = submit(&app, "save-cooldowns", vec![
        ("user_cooldown", "1"),
        ("guild_cooldown", "1"),
    ])
    .await
    .unwrap();
    assert_eq!(low.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        canonical(&low.html).contains(&summary(
            "greeting-cooldowns",
            "Not saved",
            "On the Free plan the per-member cooldown can't go below 15s. Pro servers can go as low as 3s."
        )),
        "{}",
        low.html
    );
    assert_eq!(value(&low.html, "greeting-cooldowns-user-cooldown"), Some("1"));
    assert_eq!(value(&low.html, "greeting-cooldowns-guild-cooldown"), Some("1"));
    assert_eq!(value(&low.html, "greeting-messages-morning-message"), Some(""));
    assert_eq!(value(&low.html, "greeting-messages-night-message"), Some(""));

    let sibling = submit(&app, "save-messages", vec![
        ("morning_message", &"x".repeat(1501)),
        ("night_message", "typed night"),
    ])
    .await
    .unwrap();
    assert_eq!(sibling.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        value(&sibling.html, "greeting-messages-night-message"),
        Some("typed night")
    );
    assert_eq!(value(&sibling.html, "greeting-cooldowns-user-cooldown"), Some("15"));
    assert_eq!(value(&sibling.html, "greeting-cooldowns-guild-cooldown"), Some("3"));
    assert_eq!(count(&sibling.html, r#"role="alert""#), 1, "{}", sibling.html);

    let insecure = submit(&app, "add-image", vec![
        ("kind", "night"),
        ("url", "http://example.com/a.gif"),
    ])
    .await
    .unwrap();
    assert_eq!(insecure.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        value(&insecure.html, "add-night-image-url"),
        Some("http://example.com/a.gif")
    );
    assert_eq!(value(&insecure.html, "add-morning-image-url"), Some(""));

    let unregistered =
        submit(&app, "add-channel", vec![("channel_id", "21")]).await.unwrap();
    assert_eq!(unregistered.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        unregistered
            .html
            .contains(r#"<option value="21" selected=""># chat</option>"#),
        "{}",
        unregistered.html
    );

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_refused_reaction_role_add_keeps_what_was_typed(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.guild_directory(7);

    let refused = app
        .post(
            RR_ADD,
            &[
                ("guild", "7"),
                ("channel_id", "21"),
                ("message_id", "4242"),
                ("role_id", "31"),
                ("emoji", "\u{1f514}"),
            ],
            Some(ADMIN),
        )
        .await
        .unwrap();
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        canonical(&refused.html)
            .contains(&summary_start("add-reaction-role", "Not added")),
        "{}",
        refused.html
    );
    let sorted = canonical(&refused.html);
    for typed in [
        r#"<option value="21" selected=""># chat</option>"#,
        r#"<option value="31" selected="">@Mod</option>"#,
        r#"name="message_id" pattern="[0-9]*" type="text" value="4242""#,
        "name=\"emoji\" placeholder=\"\u{2705} or <:name:id>\" required=\"\" type=\"text\" value=\"\u{1f514}\"",
    ] {
        assert_eq!(
            count(&sorted, &canonical(typed)),
            1,
            "{typed}: {}",
            refused.html
        );
    }

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn operators_see_the_channel_list_read_only(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.discord.get("/guilds/8", &guild_json(8, 1));
    app.discord.get(
        &format!("/applications/{APP_ID}/commands"),
        &list(&[command_json(400, "ping"), command_json(500, "good")]),
    );
    app.discord.get(&format!("/applications/{APP_ID}/guilds/8/commands"), "[]");
    app.discord.get(
        &format!("/applications/{APP_ID}/guilds/8/commands/500/permissions"),
        &permissions_json(8, 500, &[
            (7, 3, false),
            (21, 3, true),
            (22, 3, true),
            (31, 1, false),
        ]),
    );
    app.guild_directory(8);

    let html = app.get("/guild/8/greetings", Some(OPERATOR)).await.unwrap().html;
    assert!(
        canonical(&html).contains(&canonical(&format!(
            r#"{head}<tbody class="{TBODY}" role="rowgroup">{chat}{bots}</tbody></table></div><div class="{NEUTRAL_ALERT} warning">{ALERT_TITLE}Read-only: Discord only lets a member with Manage Server change which channels a command is allowed in.</p></div></section>"#,
            head = channel_head(),
            chat = channel_name_row("#chat"),
            bots = channel_name_row("#bots"),
        ))),
        "{html}"
    );
    assert!(html.contains("With nothing listed"), "{html}");
    assert!(!html.contains("/guild/8/greetings/add-channel"), "{html}");
    assert!(!html.contains("/guild/8/greetings/remove-channel"), "{html}");
    assert!(
        html.contains(
            r#"<form method="post" action="/guild/8/greetings/save-messages""#
        ),
        "{html}"
    );

    let refused = app
        .post(
            "/guild/8/greetings/add-channel",
            &[("guild", "8"), ("channel_id", "20")],
            Some(OPERATOR),
        )
        .await
        .unwrap();
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    let sorted = canonical(&refused.html);
    let (_, reason) = sorted
        .split_once(&summary_start("add-good-channel", "Not added"))
        .unwrap_or_else(|| panic!("{}", refused.html));
    assert!(
        reason.contains(&format!(
            r#"</p></div><div class="{NEUTRAL_ALERT} warning">{ALERT_TITLE}Read-only: "#
        )),
        "{}",
        refused.html
    );
    assert!(
        !refused.html.contains("error running server function"),
        "{}",
        refused.html
    );
    assert_eq!(app.discord.count("PUT", "/"), 0);

    let admin = app.get("/guild/8/greetings", Some(ADMIN)).await.unwrap();
    assert!(
        admin.html.contains(&load_error("Couldn't load the greetings", FORBIDDEN)),
        "{}",
        admin.html
    );

    app.pool.close().await;
}

path_param!(variant);

#[page("/test/channels/{variant}")]
async fn channel_variants(cx: &Cx) -> ViewResult<impl View> {
    let variant: &str = variant(cx);
    let channels = [
        ChannelInfo {
            id: "21".to_owned(),
            name: "chat".to_owned(),
            kind: ChannelType::GuildText,
            tags: Vec::new(),
        },
        ChannelInfo {
            id: "22".to_owned(),
            name: "bots".to_owned(),
            kind: ChannelType::GuildText,
            tags: Vec::new(),
        },
    ];
    let allowed = ["21".to_owned(), "99".to_owned()];
    let failed = (variant != "editable").then_some("boom");

    Ok(view! {
        channel_section(
            guild_id: "7",
            allowed: (variant != "unknown").then_some(allowed.as_slice()),
            channels: &channels,
            locked: variant == "locked",
            add_error: failed,
            add_field_error: failed,
            remove_error: (variant == "editable").then_some("gone")
        )
    })
}

async fn standalone(path: &str) -> TestResult<String> {
    let base = web::router()
        .assets(AssetBundle::load_dir(bundle_dir()?)?)
        .page(channel_variants);
    let router = base.build();
    let response = router.handle(Request::get(path).body(Body::empty())?).await;
    body_text(response).await
}

#[tokio::test]
async fn the_channel_section_lists_removable_channels_for_a_member() {
    let html = standalone("/test/channels/editable").await.unwrap();
    let ghost = support::btn("ghost");
    let secondary = support::btn("secondary");
    let destructive = support::btn("destructive");
    let head = format!(
        r#"<caption class="{CAPTION}">Channels where /good works</caption><thead class="{THEAD}" role="rowgroup"><tr class="{ROW}" role="row"><th class="{TH}" scope="col" role="columnheader">Channel</th><th class="{TH}" scope="col" role="columnheader">Action</th></tr></thead>"#
    );
    assert!(canonical(&html).contains(&canonical(&head)), "{html}");
    for (id, label) in [("21", "#chat"), ("99", "#unknown (99)")] {
        assert!(
            canonical(&html).contains(&canonical(&format!(
                r#"<tr class="{ROW}" role="row"><th class="{TH}" scope="row" role="rowheader" data-label="Channel">{label}</th><td class="{TD}" role="cell" data-label="Action"><form method="post" action="/guild/7/greetings/remove-channel" data-pending=""><input type="hidden" name="guild" value="7"><input type="hidden" name="channel_id" value="{id}"><div class="confirm" data-confirm=""><button type="submit" class="{ghost}" aria-label="Remove {label}" data-confirm-trigger="">Remove</button><dialog class="dialog" aria-labelledby="tc-ID" aria-describedby="tc-ID" data-confirm-dialog=""><div class="dialog-panel"><h2 class="dialog-title" id="tc-ID">Remove {label} from the /good list?</h2><p class="dialog-desc" id="tc-ID">Removing the last channel lets /good work everywhere again.</p><div class="dialog-actions"><button type="button" class="{secondary} max-md:flex-1" data-dialog-close="" autofocus="">Cancel</button><button type="submit" class="{destructive} max-md:flex-1">Remove channel</button></div>"#
            ))),
            "{label}: {html}"
        );
    }
    let sorted = canonical(&html);
    let removed_at =
        sorted.find(&summary("remove-good-channel", "Not removed", "gone")).unwrap();
    assert!(removed_at < sorted.find(r#"data-slot="table""#).unwrap(), "{html}");
    assert!(!html.contains("Not added"), "{html}");
    assert!(
        html.contains(r#"<option value="" selected="">(not set)</option><option value="22"># bots</option></select>"#)
            && !html.contains(r#"<option value="21">"#),
        "{html}"
    );
    assert!(html.contains(r#"<form method="post" action="/guild/7/greetings/add-channel" data-pending="" data-dirty-guard="">"#), "{html}");

    let locked = standalone("/test/channels/locked").await.unwrap();
    assert!(
        canonical(&locked).contains(&canonical(&format!(
            r#"{head}<tbody class="{TBODY}" role="rowgroup">{chat}{unknown}</tbody></table></div><div class="{ERROR_ALERT} error" id="add-good-channel-summary" role="alert" tabindex="-1" autofocus="">{ALERT_TITLE}Not added: boom</p></div><div class="{NEUTRAL_ALERT} warning">{ALERT_TITLE}Read-only: Discord only lets a member with Manage Server change which channels a command is allowed in.</p></div></section>"#,
            head = channel_head(),
            chat = channel_name_row("#chat"),
            unknown = channel_name_row("#unknown (99)"),
        ))),
        "{locked}"
    );
    assert!(!locked.contains("remove-channel"), "{locked}");
    assert!(!locked.contains("add-channel"), "{locked}");

    let unknown = standalone("/test/channels/unknown").await.unwrap();
    assert!(
        canonical(&unknown).contains(&canonical(&format!(
            r#"<div class="flash-region" role="status"></div><div class="{ERROR_ALERT} error" id="add-good-channel-summary" role="alert" tabindex="-1" autofocus="">{ALERT_TITLE}Not added: boom</p></div><div class="{NEUTRAL_ALERT} warning">{ALERT_TITLE}Discord didn't report which channels <code>/good</code> is allowed in, so its restrictions can't be shown or changed right now.</p></div></section>"#
        ))),
        "{unknown}"
    );
    assert!(!unknown.contains("With nothing listed"), "{unknown}");
    assert!(!unknown.contains("data-table"), "{unknown}");
}

#[tokio::test]
async fn an_unreachable_database_leaves_each_page_with_its_load_error() {
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(1))
        .connect_lazy("postgres://127.0.0.1:1/unused")
        .unwrap();
    let app = harness_without_database(pool).unwrap();

    for (path, title) in [
        ("/guild/7/levels", "Couldn't load the no-XP channels"),
        ("/guild/7/leaderboards", "Couldn't load the leaderboard"),
        ("/guild/7/reaction-roles", "Couldn't load the reaction roles"),
        ("/guild/7/greetings", "Couldn't load the greetings"),
    ] {
        let reply = app.get(path, Some("session=uncached-token")).await.unwrap();
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        let panel = format!(
            r#"<section class="{ERROR_PANEL}" role="alert" aria-labelledby="load-error-title"><h2 class="error-title" id="load-error-title">{title}</h2><p class="m-0 text-text-2">Something went wrong: "#
        );
        assert!(reply.html.contains(&panel), "{path}: {}", reply.html);
        let primary = support::btn("primary");
        let secondary = support::btn("secondary");
        assert!(
            canonical(&reply.html).contains(&canonical(&format!(
                r#"<div class="flex flex-wrap gap-2"><a href="{path}" class="{primary}">Try again</a><a href="/guilds" class="{secondary}">Back to servers</a></div></section>"#
            ))),
            "{path}: {}",
            reply.html
        );
        assert!(!reply.html.contains("error running server function"), "{path}");
        assert!(!reply.html.contains("Add a mapping"), "{path}");
    }
}

impl Harness {
    async fn seat_zayden(&self, guild: i64) -> TestResult {
        GuildPresence::joined(
            &self.pool,
            guild,
            APP_ID.cast_signed(),
            jiff::Timestamp::now(),
        )
        .await?;
        Ok(())
    }

    async fn post_admin(
        &self,
        path: &str,
        fields: &[(&str, &str)],
    ) -> TestResult<Answer> {
        self.post(path, fields, Some(ADMIN)).await
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_arcade_page_saves_the_pie_rate_and_refuses_bad_posts(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);
    app.seat_zayden(7).await.unwrap();

    let html = app.page("/guild/7/arcade").await.unwrap();
    assert!(html.contains("Pie catch"), "{html}");

    let saved = app
        .post_admin("/guild/7/arcade/save-rate", &[("guild", "7"), ("rate", "40")])
        .await
        .unwrap();
    assert_eq!(saved.status, StatusCode::SEE_OTHER);
    assert_eq!(arcade::settings::load(&pool, 7).await.unwrap().pie_rate, 40);

    let too_high = app
        .post_admin("/guild/7/arcade/save-rate", &[("guild", "7"), ("rate", "101")])
        .await
        .unwrap();
    assert_eq!(too_high.status, StatusCode::UNPROCESSABLE_ENTITY);

    let other_guild = app
        .post_admin("/guild/7/arcade/save-rate", &[("guild", "8"), ("rate", "10")])
        .await
        .unwrap();
    assert_eq!(other_guild.status, StatusCode::UNPROCESSABLE_ENTITY);

    let extra = app
        .post_admin("/guild/7/arcade/save-rate", &[
            ("guild", "7"),
            ("rate", "10"),
            ("x", "1"),
        ])
        .await
        .unwrap();
    assert_eq!(extra.status, StatusCode::UNPROCESSABLE_ENTITY);

    let member = app
        .post(
            "/guild/7/arcade/save-rate",
            &[("guild", "7"), ("rate", "10")],
            Some(MEMBER),
        )
        .await
        .unwrap();
    assert_eq!(member.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(arcade::settings::load(&pool, 7).await.unwrap().pie_rate, 40);

    let unknown =
        app.post_admin("/guild/7/arcade/nope", &[("guild", "7")]).await.unwrap();
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_discover_page_saves_chess_only_for_a_text_channel(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);
    app.discord.get(
        "/guilds/7/channels",
        &list(&[channel_json(21, "chat", 0, 2), channel_json(24, "voice", 2, 3)]),
    );
    app.seat_zayden(7).await.unwrap();

    let html = app.page("/guild/7/discover").await.unwrap();
    assert!(html.contains("Daily chess puzzle"), "{html}");

    let voice = app
        .post_admin("/guild/7/discover/save-chess", &[
            ("guild", "7"),
            ("channel_id", "24"),
            ("hour", "7"),
        ])
        .await
        .unwrap();
    assert_eq!(voice.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        discover::settings::get(&pool, 7).await.unwrap().chess_channel_id,
        None
    );

    let saved = app
        .post_admin("/guild/7/discover/save-chess", &[
            ("guild", "7"),
            ("channel_id", "21"),
            ("hour", "7"),
        ])
        .await
        .unwrap();
    assert_eq!(saved.status, StatusCode::SEE_OTHER);
    let stored = discover::settings::get(&pool, 7).await.unwrap();
    assert_eq!(stored.chess_channel_id, Some(21));
    assert_eq!(stored.chess_hour_utc, 7);
    assert_eq!(stored.freegames_seen_ids, Vec::<i64>::new());
    assert_eq!(stored.chess_last_posted, None);

    let posted = jiff::civil::date(2026, 1, 2);
    assert!(discover::settings::claim_chess(&pool, 7, posted).await.unwrap());
    assert!(
        discover::settings::claim_freegames(&pool, 7, &[], &[5, 6]).await.unwrap()
    );

    let resaved = app
        .post_admin("/guild/7/discover/save-chess", &[
            ("guild", "7"),
            ("channel_id", "21"),
            ("hour", "9"),
        ])
        .await
        .unwrap();
    assert_eq!(resaved.status, StatusCode::SEE_OTHER);
    let stored = discover::settings::get(&pool, 7).await.unwrap();
    assert_eq!(stored.chess_hour_utc, 9);
    assert_eq!(stored.chess_last_posted, Some(posted));
    assert_eq!(stored.freegames_seen_ids, [5, 6]);

    let off = app
        .post_admin("/guild/7/discover/chess-off", &[("guild", "7")])
        .await
        .unwrap();
    assert_eq!(off.status, StatusCode::SEE_OTHER);
    let stored = discover::settings::get(&pool, 7).await.unwrap();
    assert_eq!(stored.chess_channel_id, None);
    assert_eq!(stored.chess_hour_utc, 9);
    assert_eq!(stored.chess_last_posted, Some(posted));
    assert_eq!(stored.freegames_seen_ids, [5, 6]);

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_arcade_page_removes_unlisted_pie_channels_and_enforces_the_cap(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);
    app.seat_zayden(7).await.unwrap();

    arcade::settings::add_pie_channel(&pool, 7, 999, BY).await.unwrap();
    let removed = app
        .post_admin("/guild/7/arcade/remove-pie", &[
            ("guild", "7"),
            ("channel_id", "999"),
        ])
        .await
        .unwrap();
    assert_eq!(removed.status, StatusCode::SEE_OTHER);
    assert_eq!(
        arcade::settings::load(&pool, 7).await.unwrap().pie_channel_ids,
        Vec::<i64>::new()
    );
    let again = app
        .post_admin("/guild/7/arcade/remove-pie", &[
            ("guild", "7"),
            ("channel_id", "999"),
        ])
        .await
        .unwrap();
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY);

    for id in 1001..=1010 {
        arcade::settings::add_pie_channel(&pool, 7, id, BY).await.unwrap();
    }
    let full = app
        .post_admin("/guild/7/arcade/add-pie", &[
            ("guild", "7"),
            ("channel_id", "21"),
        ])
        .await
        .unwrap();
    assert_eq!(full.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(full.html.contains("at most 10 pie channels"), "{}", full.html);
    assert_eq!(
        arcade::settings::load(&pool, 7).await.unwrap().pie_channel_ids.len(),
        10
    );

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_counting_page_adds_and_removes_channels_and_enforces_the_free_cap(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);
    app.seat_zayden(7).await.unwrap();

    counting::settings::add_channel(&pool, Slot::Zayden, 7, 999, false, BY)
        .await
        .unwrap();
    let full = app
        .post_admin("/guild/7/counting/add-channel", &[
            ("guild", "7"),
            ("channel_id", "21"),
        ])
        .await
        .unwrap();
    assert_eq!(full.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        full.html.contains("free servers get 1 counting channel"),
        "{}",
        full.html
    );
    assert_eq!(counting::settings::list(&pool, 7).await.unwrap().len(), 1);

    let removed = app
        .post_admin("/guild/7/counting/remove-channel", &[
            ("guild", "7"),
            ("channel_id", "999"),
        ])
        .await
        .unwrap();
    assert_eq!(removed.status, StatusCode::SEE_OTHER);
    assert_eq!(counting::settings::list(&pool, 7).await.unwrap(), Vec::new());

    let again = app
        .post_admin("/guild/7/counting/remove-channel", &[
            ("guild", "7"),
            ("channel_id", "999"),
        ])
        .await
        .unwrap();
    assert_eq!(again.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(again.html.contains("not on this server's list"), "{}", again.html);

    let added = app
        .post_admin("/guild/7/counting/add-channel", &[
            ("guild", "7"),
            ("channel_id", "21"),
        ])
        .await
        .unwrap();
    assert_eq!(added.status, StatusCode::SEE_OTHER);
    let listed = counting::settings::list(&pool, 7).await.unwrap();
    assert_eq!(listed.iter().map(|c| c.channel_id).collect::<Vec<_>>(), [21]);

    app.pool.close().await;
}

const fn rules_fields<'a>(
    consecutive: &'a str,
    cooldown: &'a str,
) -> [(&'a str, &'a str); 13] {
    [
        ("guild", "7"),
        ("channel_id", "21"),
        ("consecutive", consecutive),
        ("cooldown", cooldown),
        ("checkpoint", "50"),
        ("talking", "true"),
        ("ignore_bots", "false"),
        ("math", "true"),
        ("delete_wrong", "true"),
        ("render_math", "true"),
        ("topic", "false"),
        ("easter_eggs", "true"),
        ("global_listed", "true"),
    ]
}

const fn mode_fields<'a>(
    system: &'a str,
    start: &'a str,
    step: &'a str,
) -> [(&'a str, &'a str); 6] {
    [
        ("guild", "7"),
        ("channel_id", "21"),
        ("system", system),
        ("sequence", "step"),
        ("start", start),
        ("step", step),
    ]
}

fn next_number(rows: &[counting::store::ChannelRow]) -> Option<i64> {
    let row = rows.first()?;
    counting::engine::expected(&row.state, row.rules)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_counting_page_saves_channel_rules_and_refuses_out_of_range_values(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);
    app.seat_zayden(7).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 7, 21, false, BY)
        .await
        .unwrap();

    let saved = app
        .post_admin("/guild/7/counting/save-rules", &rules_fields("3", "30"))
        .await
        .unwrap();
    assert_eq!(saved.status, StatusCode::SEE_OTHER);
    let config = counting::settings::load(&pool, 21).await.unwrap().unwrap();
    assert_eq!(config.consecutive, 3);
    assert_eq!(config.cooldown_secs, 30);
    assert_eq!(config.checkpoint_every, 50);
    assert!(config.talking);
    assert!(!config.ignore_bots);
    assert!(config.math);
    assert!(config.delete_wrong);
    assert!(config.render_math);

    let too_many = app
        .post_admin("/guild/7/counting/save-rules", &rules_fields("11", "30"))
        .await
        .unwrap();
    assert_eq!(too_many.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        too_many.html.contains("consecutive must be a whole number from 0 to 10"),
        "{}",
        too_many.html
    );
    let config = counting::settings::load(&pool, 21).await.unwrap().unwrap();
    assert_eq!(config.consecutive, 3);

    let not_a_number = app
        .post_admin("/guild/7/counting/save-rules", &rules_fields("3", "abc"))
        .await
        .unwrap();
    assert_eq!(not_a_number.status, StatusCode::UNPROCESSABLE_ENTITY);

    let mut extra = rules_fields("3", "30").to_vec();
    extra.push(("x", "1"));
    let extra =
        app.post_admin("/guild/7/counting/save-rules", &extra).await.unwrap();
    assert_eq!(extra.status, StatusCode::UNPROCESSABLE_ENTITY);

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_counting_page_changes_mode_and_sets_the_count(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);
    app.seat_zayden(7).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 7, 21, false, BY)
        .await
        .unwrap();

    let mode = app
        .post_admin(
            "/guild/7/counting/save-mode",
            &mode_fields("decimal", "10", "5"),
        )
        .await
        .unwrap();
    assert_eq!(mode.status, StatusCode::SEE_OTHER);
    let rows = counting::store::guild_channels(&pool, 7).await.unwrap();
    assert_eq!(rows[0].rules.sequence, counting::sequence::Sequence::Step {
        start: 10,
        step: 5
    });

    let count = app
        .post_admin("/guild/7/counting/set-count", &[
            ("guild", "7"),
            ("channel_id", "21"),
            ("value", "20"),
        ])
        .await
        .unwrap();
    assert_eq!(count.status, StatusCode::SEE_OTHER);
    let rows = counting::store::guild_channels(&pool, 7).await.unwrap();
    assert_eq!(next_number(&rows), Some(25));

    let same = app
        .post_admin(
            "/guild/7/counting/save-mode",
            &mode_fields("decimal", "10", "5"),
        )
        .await
        .unwrap();
    assert_eq!(same.status, StatusCode::SEE_OTHER);
    let rows = counting::store::guild_channels(&pool, 7).await.unwrap();
    assert_eq!(next_number(&rows), Some(25));

    let zero = app
        .post_admin(
            "/guild/7/counting/save-mode",
            &mode_fields("decimal", "10", "0"),
        )
        .await
        .unwrap();
    assert_eq!(zero.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(zero.html.contains("step can't be 0"), "{}", zero.html);

    let off_sequence = app
        .post_admin("/guild/7/counting/set-count", &[
            ("guild", "7"),
            ("channel_id", "21"),
            ("value", "21"),
        ])
        .await
        .unwrap();
    assert_eq!(off_sequence.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        off_sequence.html.contains("isn't in this channel's sequence"),
        "{}",
        off_sequence.html
    );

    let roman = app
        .post_admin("/guild/7/counting/save-mode", &mode_fields("roman", "-5", "1"))
        .await
        .unwrap();
    assert_eq!(roman.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(roman.html.contains("that sequence can't be written"), "{}", roman.html);

    let huge = app
        .post_admin(
            "/guild/7/counting/save-mode",
            &mode_fields("decimal", "2000000000000", "1"),
        )
        .await
        .unwrap();
    assert_eq!(huge.status, StatusCode::UNPROCESSABLE_ENTITY);

    let rows = counting::store::guild_channels(&pool, 7).await.unwrap();
    assert_eq!(next_number(&rows), Some(25));

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_counting_page_switches_to_tenths(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);
    app.seat_zayden(7).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 7, 21, false, BY)
        .await
        .unwrap();

    let saved = app
        .post_admin("/guild/7/counting/save-mode", &mode_fields("tenths", "1", "1"))
        .await
        .unwrap();
    assert_eq!(saved.status, StatusCode::SEE_OTHER);
    let rows = counting::store::guild_channels(&pool, 7).await.unwrap();
    assert_eq!(rows[0].system, counting::system::NumberSystem::Tenths);

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_counting_page_adds_and_removes_filters(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);
    app.seat_zayden(7).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 7, 21, false, BY)
        .await
        .unwrap();

    let added = app
        .post_admin("/guild/7/counting/add-filter", &[
            ("guild", "7"),
            ("channel_id", "21"),
            ("pattern", "(?i)<b>spam</b>"),
        ])
        .await
        .unwrap();
    assert_eq!(added.status, StatusCode::SEE_OTHER);
    let filters = counting::filter::list(&pool, 7, 21).await.unwrap();
    assert_eq!(filters.len(), 1);

    let invalid = app
        .post_admin("/guild/7/counting/add-filter", &[
            ("guild", "7"),
            ("channel_id", "21"),
            ("pattern", "("),
        ])
        .await
        .unwrap();
    assert_eq!(invalid.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        invalid.html.contains("That isn&#39;t a valid regular expression.")
            || invalid.html.contains("That isn't a valid regular expression."),
        "{}",
        invalid.html
    );
    assert!(!invalid.html.contains("<b>spam</b>"), "{}", invalid.html);

    let duplicate = app
        .post_admin("/guild/7/counting/add-filter", &[
            ("guild", "7"),
            ("channel_id", "21"),
            ("pattern", "(?i)<b>spam</b>"),
        ])
        .await
        .unwrap();
    assert_eq!(duplicate.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        duplicate.html.contains("that filter already exists"),
        "{}",
        duplicate.html
    );

    let id = filters[0].id.to_string();
    let removed = app
        .post_admin("/guild/7/counting/remove-filter", &[
            ("guild", "7"),
            ("channel_id", "21"),
            ("filter_id", id.as_str()),
        ])
        .await
        .unwrap();
    assert_eq!(removed.status, StatusCode::SEE_OTHER);
    assert_eq!(counting::filter::list(&pool, 7, 21).await.unwrap().len(), 0);

    let missing = app
        .post_admin("/guild/7/counting/remove-filter", &[
            ("guild", "7"),
            ("channel_id", "21"),
            ("filter_id", id.as_str()),
        ])
        .await
        .unwrap();
    assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        missing.html.contains("that filter no longer exists"),
        "{}",
        missing.html
    );

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_counting_page_sets_saves_cap_and_bypass_and_fail_roles(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);
    app.seat_zayden(7).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 7, 21, false, BY)
        .await
        .unwrap();

    let cap = app
        .post_admin("/guild/7/counting/save-cap", &[("guild", "7"), ("cap", "3")])
        .await
        .unwrap();
    assert_eq!(cap.status, StatusCode::SEE_OTHER);
    assert_eq!(counting::saves::guild(&pool, Slot::Zayden, 7).await.unwrap().cap, 3);
    let too_big = app
        .post_admin("/guild/7/counting/save-cap", &[("guild", "7"), ("cap", "9")])
        .await
        .unwrap();
    assert_eq!(too_big.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(counting::saves::guild(&pool, Slot::Zayden, 7).await.unwrap().cap, 3);

    let bypass = |role: &'static str| {
        [("guild", "7"), ("channel_id", "21"), ("role_id", role)]
    };
    let added =
        app.post_admin("/guild/7/counting/add-bypass", &bypass("30")).await.unwrap();
    assert_eq!(added.status, StatusCode::SEE_OTHER);
    let config = counting::settings::load(&pool, 21).await.unwrap().unwrap();
    assert_eq!(config.bypass_role_ids, [30]);
    let unknown = app
        .post_admin("/guild/7/counting/add-bypass", &bypass("999"))
        .await
        .unwrap();
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(unknown.html.contains("not on this server"), "{}", unknown.html);
    let removed = app
        .post_admin("/guild/7/counting/remove-bypass", &bypass("30"))
        .await
        .unwrap();
    assert_eq!(removed.status, StatusCode::SEE_OTHER);
    let config = counting::settings::load(&pool, 21).await.unwrap().unwrap();
    assert_eq!(config.bypass_role_ids, Vec::<i64>::new());

    let fail_role = |role: &'static str| {
        [("guild", "7"), ("channel_id", "21"), ("role_id", role), ("minutes", "15")]
    };
    let refused = app
        .post_admin("/guild/7/counting/save-fail-role", &fail_role("30"))
        .await
        .unwrap();
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        refused
            .html
            .contains("you need the Manage Roles permission to set a fail role"),
        "{}",
        refused.html
    );

    app.discord.get(
        "/users/@me",
        r#"{"accent_color":null,"avatar":null,"banner":null,"bot":true,"discriminator":"0","id":"900","mfa_enabled":false,"username":"Zayden"}"#,
    );
    app.discord.get(
        "/guilds/7/members/900",
        r#"{"communication_disabled_until":null,"deaf":false,"flags":0,"joined_at":null,"mute":false,"nick":null,"roles":["31"],"user":{"accent_color":null,"avatar":null,"avatar_decoration":null,"avatar_decoration_data":null,"banner":null,"discriminator":"0","id":"900","username":"Zayden"}}"#,
    );

    let too_high = app
        .post("/guild/7/counting/save-fail-role", &fail_role("31"), Some(OPERATOR))
        .await
        .unwrap();
    assert_eq!(too_high.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        too_high.html.contains("above Zayden's highest role or your own"),
        "{}",
        too_high.html
    );

    let set = app
        .post("/guild/7/counting/save-fail-role", &fail_role("30"), Some(OPERATOR))
        .await
        .unwrap();
    assert_eq!(set.status, StatusCode::SEE_OTHER);
    let config = counting::settings::load(&pool, 21).await.unwrap().unwrap();
    assert_eq!(config.fail_role_id, Some(30));
    assert_eq!(config.fail_role_secs, 900);

    let cleared = app
        .post_admin("/guild/7/counting/save-fail-role", &fail_role(""))
        .await
        .unwrap();
    assert_eq!(cleared.status, StatusCode::SEE_OTHER);
    let config = counting::settings::load(&pool, 21).await.unwrap().unwrap();
    assert_eq!(config.fail_role_id, None);
    assert_eq!(config.fail_role_secs, 0);

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_counting_page_refuses_unsafe_fail_roles_and_foreign_channels(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);
    app.discord.get(
        "/guilds/7/roles",
        &list(&[
            role_json(7, "@everyone", 0),
            role_with(40, "Admin", false, "8"),
            role_with(41, "Janitor", false, "8192"),
            role_with(42, "Integration", true, "0"),
        ]),
    );
    app.seat_zayden(7).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 7, 21, false, BY)
        .await
        .unwrap();

    for role in ["40", "41", "42", "7"] {
        let refused = app
            .post(
                "/guild/7/counting/save-fail-role",
                &[
                    ("guild", "7"),
                    ("channel_id", "21"),
                    ("role_id", role),
                    ("minutes", "15"),
                ],
                Some(OPERATOR),
            )
            .await
            .unwrap();
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{role}");
        assert!(
            refused.html.contains("pick a plain role for the fail role"),
            "{role}: {}",
            refused.html
        );
        let config = counting::settings::load(&pool, 21).await.unwrap().unwrap();
        assert_eq!(config.fail_role_id, None, "{role}");
    }

    counting::settings::add_channel(&pool, Slot::Zayden, 8, 22, false, BY)
        .await
        .unwrap();
    let before = counting::settings::list(&pool, 8).await.unwrap();
    let foreign: [(&str, &[(&str, &str)]); 4] = [
        ("save-rules", &[
            ("consecutive", "4"),
            ("cooldown", "30"),
            ("checkpoint", "50"),
            ("talking", "true"),
            ("ignore_bots", "false"),
            ("math", "true"),
            ("delete_wrong", "true"),
            ("render_math", "true"),
        ]),
        ("set-count", &[("value", "20")]),
        ("add-bypass", &[("role_id", "30")]),
        ("save-webhook", &[("enabled", "false")]),
    ];
    for (action, extra) in foreign {
        let mut fields = vec![("guild", "7"), ("channel_id", "22")];
        fields.extend_from_slice(extra);
        let refused = app
            .post_admin(&format!("/guild/7/counting/{action}"), &fields)
            .await
            .unwrap();
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{action}");
    }
    assert_eq!(counting::settings::list(&pool, 8).await.unwrap(), before);

    let mut mismatch = rules_fields("3", "30").to_vec();
    mismatch[0] = ("guild", "8");
    let mismatch =
        app.post_admin("/guild/7/counting/save-rules", &mismatch).await.unwrap();
    assert_eq!(mismatch.status, StatusCode::UNPROCESSABLE_ENTITY);

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_counting_page_shows_a_failure_only_on_its_channel(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);
    app.seat_zayden(7).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 7, 21, true, BY)
        .await
        .unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 7, 20, true, BY)
        .await
        .unwrap();

    let failed = app
        .post_admin("/guild/7/counting/save-rules", &rules_fields("11", "30"))
        .await
        .unwrap();
    assert_eq!(failed.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(failed.html.contains("counting-rules-21-summary"), "{}", failed.html);
    assert!(!failed.html.contains("counting-rules-20-summary"), "{}", failed.html);

    let mut unlisted = rules_fields("3", "30").to_vec();
    unlisted[1] = ("channel_id", "23");
    let unlisted =
        app.post_admin("/guild/7/counting/save-rules", &unlisted).await.unwrap();
    assert_eq!(unlisted.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        unlisted.html.contains("not on this server's list"),
        "{}",
        unlisted.html
    );

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_counting_page_refuses_webhooks_without_pro(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);
    app.seat_zayden(7).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 7, 21, false, BY)
        .await
        .unwrap();

    let on = app
        .post_admin("/guild/7/counting/save-webhook", &[
            ("guild", "7"),
            ("channel_id", "21"),
            ("enabled", "true"),
        ])
        .await
        .unwrap();
    assert_eq!(on.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(on.html.contains("webhook reposts need Zayden Pro"), "{}", on.html);

    let off = app
        .post_admin("/guild/7/counting/save-webhook", &[
            ("guild", "7"),
            ("channel_id", "21"),
            ("enabled", "false"),
        ])
        .await
        .unwrap();
    assert_eq!(off.status, StatusCode::SEE_OTHER);

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_counting_page_lists_channel_settings_and_math_help(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.mock_free_guild(7);
    app.guild_directory(7);
    app.seat_zayden(7).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 7, 21, false, BY)
        .await
        .unwrap();

    let html = app.page("/guild/7/counting").await.unwrap();
    for text in [
        "Settings for",
        "Math input",
        "Save cap",
        "Automations",
        "Roles for top players and for reaching a score are on the",
        r#"href="/guild/7/rewards""#,
        "Liveboard",
        "Run history",
        "No finished runs yet.",
        "Show this channel on global leaderboards",
        "/counting saves buy",
    ] {
        assert!(html.contains(text), "{text}: {html}");
    }

    counting::store::set_count(&pool, 7, 21, Some(5), BY).await.unwrap();
    let charted = app.page("/guild/7/counting").await.unwrap();
    for text in [
        r#"viewBox="0 0 600 176""#,
        r#"<rect x="0" y="0" width="598" height="160""#,
        "Current run: #5",
        "Recent runs as a table",
    ] {
        assert!(charted.contains(text), "{text}: {charted}");
    }

    app.pool.close().await;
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

/// Replaces `element_id` values, which hash the render site, with `tc-ID`.
fn opaque_ids(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some((head, tail)) = rest.split_once("\"tc-") {
        out.push_str(head);
        out.push_str("\"tc-ID\"");
        rest = tail.split_once('"').map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
}

const BOT_USER: &str = r#"{"accent_color":null,"avatar":null,"banner":null,"bot":true,"discriminator":"0","id":"900","mfa_enabled":false,"username":"Zayden"}"#;

fn member_with_roles(id: u64, roles: &[&str]) -> String {
    let roles =
        roles.iter().map(|r| format!("\"{r}\"")).collect::<Vec<_>>().join(",");
    format!(
        r#"{{"communication_disabled_until":null,"deaf":false,"flags":0,"joined_at":null,"mute":false,"nick":null,"roles":[{roles}],"user":{{"accent_color":null,"avatar":null,"avatar_decoration":null,"avatar_decoration_data":null,"banner":null,"discriminator":"0","id":"{id}","username":"u{id}"}}}}"#
    )
}

impl Harness {
    async fn counting_guild(&self, guild: i64, pro: bool) -> TestResult {
        let id = guild.cast_unsigned();
        self.mock_free_guild(id);
        self.guild_directory(id);
        self.seat_zayden(guild).await?;
        if pro {
            self.app
                .entitlements
                .grant(EntitlementScope::Guild(id), Tier::Pro, "test", "pro", None)
                .await?;
        }
        Ok(())
    }

    fn mock_hierarchy(
        &self,
        guild: u64,
        bot_roles: &[&str],
        invoker_roles: &[&str],
    ) {
        self.discord.get("/users/@me", BOT_USER);
        self.discord.get(
            &format!("/guilds/{guild}/members/900"),
            &member_with_roles(900, bot_roles),
        );
        self.discord.get(
            &format!("/guilds/{guild}/members/41"),
            &member_with_roles(41, invoker_roles),
        );
    }
}

const fn automation_fields<'a>(
    guild: &'a str,
    channel: &'a str,
    trigger: &'a str,
    n: &'a str,
    action: &'a str,
    role: &'a str,
    content: &'a str,
) -> [(&'a str, &'a str); 9] {
    [
        ("guild", guild),
        ("channel_id", channel),
        ("trigger", trigger),
        ("n", n),
        ("action", action),
        ("role_id", role),
        ("content", content),
        ("pattern", ""),
        ("target", ""),
    ]
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn counting_automations_are_added_limited_and_validated(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.counting_guild(7, false).await.unwrap();
    app.counting_guild(12, true).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 7, 21, false, BY)
        .await
        .unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 12, 21 + 100, true, BY)
        .await
        .unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 8, 55, false, BY)
        .await
        .unwrap();
    app.mock_hierarchy(12, &["31"], &["31"]);

    let role = app
        .post_admin(
            "/guild/12/counting/add-automation",
            &automation_fields("12", "121", "at", "5", "add_role", "30", ""),
        )
        .await
        .unwrap();
    assert_eq!(role.status, StatusCode::SEE_OTHER, "{}", role.html);
    let rules =
        counting::automation_store::list_rules(&pool, 12, 121).await.unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].action, counting::automation::Action::AddRole(30));

    let fail = app
        .post_admin(
            "/guild/7/counting/add-automation",
            &automation_fields("7", "21", "fail", "not a number", "lock", "", ""),
        )
        .await
        .unwrap();
    assert_eq!(fail.status, StatusCode::SEE_OTHER, "{}", fail.html);
    let rules = counting::automation_store::list_rules(&pool, 7, 21).await.unwrap();
    assert_eq!(rules[0].trigger, counting::automation::Trigger::Fail);

    for n in ["10", "20"] {
        let more = app
            .post_admin(
                "/guild/7/counting/add-automation",
                &automation_fields("7", "21", "at", n, "pin", "", ""),
            )
            .await
            .unwrap();
        assert_eq!(more.status, StatusCode::SEE_OTHER, "{}", more.html);
    }
    let full = app
        .post_admin(
            "/guild/7/counting/add-automation",
            &automation_fields("7", "21", "at", "30", "pin", "", ""),
        )
        .await
        .unwrap();
    assert_eq!(full.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(full.html.contains("free servers get 3 automations"), "{}", full.html);
    assert_eq!(
        counting::automation_store::list_rules(&pool, 7, 21).await.unwrap().len(),
        3
    );

    let emoji = app
        .post_admin(
            "/guild/12/counting/add-automation",
            &automation_fields("12", "121", "at", "7", "react", "", "not an emoji"),
        )
        .await
        .unwrap();
    assert_eq!(emoji.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(emoji.html.contains("single standard emoji"), "{}", emoji.html);
    assert!(
        emoji.html.contains(r#"id="counting-automation-add-121-content-error""#),
        "{}",
        emoji.html
    );

    let foreign = app
        .post_admin(
            "/guild/7/counting/add-automation",
            &automation_fields("7", "55", "at", "5", "pin", "", ""),
        )
        .await
        .unwrap();
    assert_eq!(foreign.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(foreign.html.contains("not on this server's list"), "{}", foreign.html);
    assert_eq!(
        counting::automation_store::list_rules(&pool, 8, 55).await.unwrap(),
        []
    );

    let unlisted = app
        .post_admin(
            "/guild/7/counting/add-automation",
            &automation_fields("7", "22", "at", "5", "pin", "", ""),
        )
        .await
        .unwrap();
    assert_eq!(unlisted.status, StatusCode::UNPROCESSABLE_ENTITY);

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn removing_an_automation_of_another_guild_deletes_nothing(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.counting_guild(7, false).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 7, 21, false, BY)
        .await
        .unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 8, 55, false, BY)
        .await
        .unwrap();
    let rule = counting::automation_store::add_rule(
        &pool,
        8,
        55,
        &counting::automation::Trigger::At(5),
        &counting::automation::Action::Pin,
        3,
        BY,
    )
    .await
    .unwrap()
    .to_string();

    for channel in ["55", "21"] {
        let reply = app
            .post_admin("/guild/7/counting/remove-automation", &[
                ("guild", "7"),
                ("channel_id", channel),
                ("rule_id", &rule),
            ])
            .await
            .unwrap();
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            reply.html.contains("that automation no longer exists"),
            "{}",
            reply.html
        );
    }
    assert_eq!(
        counting::automation_store::list_rules(&pool, 8, 55).await.unwrap().len(),
        1
    );

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn liveboards_need_pro_and_a_channel_of_this_guild(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.counting_guild(7, false).await.unwrap();
    app.counting_guild(12, true).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 7, 21, false, BY)
        .await
        .unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 12, 121, true, BY)
        .await
        .unwrap();

    let free = app
        .post_admin("/guild/7/counting/save-liveboard", &[
            ("guild", "7"),
            ("channel_id", "21"),
            ("target_channel_id", "22"),
        ])
        .await
        .unwrap();
    assert_eq!(free.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(free.html.contains("liveboards need Zayden Pro"), "{}", free.html);

    let foreign = app
        .post_admin("/guild/12/counting/save-liveboard", &[
            ("guild", "12"),
            ("channel_id", "121"),
            ("target_channel_id", "999"),
        ])
        .await
        .unwrap();
    assert_eq!(foreign.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        foreign.html.contains("pick a text or announcement channel"),
        "{}",
        foreign.html
    );
    assert_eq!(
        counting::automation_store::liveboard(&pool, 121).await.unwrap(),
        None
    );

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn role_settings_respect_the_invoker_and_bot_hierarchy(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.counting_guild(12, false).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 12, 121, false, BY)
        .await
        .unwrap();
    let form = [
        ("guild", "12"),
        ("channel_id", "121"),
        ("last_counter_role_id", "31"),
        ("ruiner_role_id", ""),
    ];
    let stored = || async {
        counting::settings::load(&pool, 121)
            .await
            .unwrap()
            .unwrap()
            .last_counter_role_id
    };

    app.mock_hierarchy(12, &["31"], &["30"]);
    let low =
        app.post_admin("/guild/12/counting/save-unique-roles", &form).await.unwrap();
    assert_eq!(low.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        low.html.contains("above Zayden's highest role or your own"),
        "{}",
        low.html
    );
    assert_eq!(stored().await, None);

    app.mock_hierarchy(12, &["31"], &["30", "31"]);
    let equal =
        app.post_admin("/guild/12/counting/save-unique-roles", &form).await.unwrap();
    assert_eq!(
        equal.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "bot ceiling equals role"
    );

    app.discord.get("/guilds/12", &guild_json(12, 41));
    let owner =
        app.post_admin("/guild/12/counting/save-unique-roles", &form).await.unwrap();
    assert_eq!(owner.status, StatusCode::UNPROCESSABLE_ENTITY, "bot still too low");

    app.discord.get(
        "/guilds/12/roles",
        &list(&[
            role_json(12, "@everyone", 0),
            role_json(30, "Member", 1),
            role_json(31, "Mod", 2),
            role_json(32, "Bot", 5),
        ]),
    );
    app.mock_hierarchy(12, &["32"], &["30"]);
    let owner =
        app.post_admin("/guild/12/counting/save-unique-roles", &form).await.unwrap();
    assert_eq!(owner.status, StatusCode::SEE_OTHER, "{}", owner.html);
    assert_eq!(stored().await, Some(31));

    app.discord.get("/guilds/12", &guild_json(12, 1));
    let again = [("last_counter_role_id", ""), ("ruiner_role_id", "31")];
    let fields = [("guild", "12"), ("channel_id", "121"), again[0], again[1]];
    let member = app
        .post_admin("/guild/12/counting/save-unique-roles", &fields)
        .await
        .unwrap();
    assert_eq!(
        member.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "invoker below role"
    );

    app.discord.get("/guilds/12/members/41", "{}");
    let operator = app
        .post("/guild/12/counting/save-unique-roles", &fields, Some(OPERATOR))
        .await
        .unwrap();
    assert_eq!(operator.status, StatusCode::SEE_OTHER, "{}", operator.html);

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_counting_goal_must_be_ahead_and_can_be_cleared(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.counting_guild(7, false).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, 7, 21, false, BY)
        .await
        .unwrap();
    counting::store::set_count(&pool, 7, 21, Some(10), BY).await.unwrap();
    let goal = |value: &'static str| {
        [("guild", "7"), ("channel_id", "21"), ("goal", value)]
    };
    let stored = || async {
        counting::settings::load(&pool, 21).await.unwrap().unwrap().goal
    };

    for behind in ["10", "3"] {
        let reply = app
            .post_admin("/guild/7/counting/save-goal", &goal(behind))
            .await
            .unwrap();
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            reply.html.contains("the goal must be ahead of the current count"),
            "{}",
            reply.html
        );
    }
    assert_eq!(stored().await, None);

    let set =
        app.post_admin("/guild/7/counting/save-goal", &goal("50")).await.unwrap();
    assert_eq!(set.status, StatusCode::SEE_OTHER, "{}", set.html);
    assert_eq!(stored().await, Some(50));

    let cleared =
        app.post_admin("/guild/7/counting/save-goal", &goal("")).await.unwrap();
    assert_eq!(cleared.status, StatusCode::SEE_OTHER, "{}", cleared.html);
    assert_eq!(stored().await, None);

    app.pool.close().await;
}

const REWARDS: &str = "/guild/12/rewards";
const ZAYDEN_BOT: i64 = 900;
const MARIA_BOT: i64 = 901;

fn member_route(action: &str) -> String {
    format!("{REWARDS}/{action}")
}

fn rewards_load_error() -> String {
    load_error("Couldn't load rewards", FORBIDDEN)
}

const fn milestone_fields<'a>(
    guild: &'a str,
    bot: &'a str,
    stat: &'a str,
    threshold: &'a str,
    role: &'a str,
) -> [(&'a str, &'a str); 6] {
    [
        ("guild", guild),
        ("bot", bot),
        ("stat", stat),
        ("threshold", threshold),
        ("role_id", role),
        ("sticky", "true"),
    ]
}

const fn winner_fields<'a>(
    guild: &'a str,
    board: &'a str,
    channel: &'a str,
    role: &'a str,
    announce: &'a str,
) -> [(&'a str, &'a str); 7] {
    [
        ("guild", guild),
        ("bot", "zayden"),
        ("board", board),
        ("channel_id", channel),
        ("places", "3"),
        ("role_id", role),
        ("announce_channel_id", announce),
    ]
}

const fn live_fields<'a>(
    board: &'a str,
    ranked: &'a str,
    target: &'a str,
) -> [(&'a str, &'a str); 6] {
    [
        ("guild", "12"),
        ("bot", "zayden"),
        ("board", board),
        ("scope", "server"),
        ("scope_channel_id", ranked),
        ("target_channel_id", target),
    ]
}

impl Harness {
    async fn default_bot(
        &self,
        application_id: u64,
        slot: Slot,
        bot_user_id: i64,
    ) -> TestResult {
        ApplicationStore::register_default(&self.pool, &NewApplication {
            application_id: application_id.cast_signed(),
            slot,
            bot_user_id,
            name: slot.name(),
            avatar: None,
        })
        .await?;
        Ok(())
    }

    async fn queued(&self, application_id: u64, kind: &str) -> TestResult<bool> {
        let due =
            ScheduledTasks::next_due(&self.pool, application_id.cast_signed(), &[
                kind,
            ])
            .await?;
        Ok(due.is_some())
    }

    async fn rules(&self, guild: i64, slot: Slot) -> TestResult<Vec<String>> {
        Ok(milestones::rules::list(&self.pool, guild, slot)
            .await?
            .into_iter()
            .map(|rule| format!("{}/{}/{}", rule.stat, rule.threshold, rule.role_id))
            .collect())
    }

    async fn winner_rules(&self, guild: i64) -> TestResult<Vec<i64>> {
        Ok(leaderboard::podium::list(&self.pool, guild, Slot::Zayden)
            .await?
            .into_iter()
            .map(|rule| rule.id)
            .collect())
    }

    /// The roles of guild 12, with one of each kind that can't be given.
    fn mock_reward_roles(&self) {
        self.discord.get(
            "/guilds/12/roles",
            &list(&[
                role_json(12, "@everyone", 0),
                role_json(30, "Member", 1),
                role_json(31, "Mod", 2),
                role_json(32, "Helper", 3),
                role_with(33, "Admins", false, "8"),
                role_json(34, "Above", 5),
                role_json(35, "Top", 6),
            ]),
        );
    }

    /// Adds, then checks the redirect to `section` and returns the page.
    async fn rewarded(
        &self,
        action: &str,
        fields: &[(&str, &str)],
        section: &str,
    ) -> TestResult<Answer> {
        let reply = self.post_admin(&member_route(action), fields).await?;
        let wanted = format!("{REWARDS}#{section}");
        if reply.status != StatusCode::SEE_OTHER
            || reply.location.as_deref() != Some(wanted.as_str())
        {
            return Err(format!(
                "{action} answered {} {:?}: {}",
                reply.status, reply.location, reply.html
            )
            .into());
        }
        self.follow(&reply).await
    }

    /// Posts something that must be refused with `message`.
    async fn refused(
        &self,
        path: &str,
        fields: &[(&str, &str)],
        message: &str,
    ) -> TestResult<String> {
        let reply = self.post_admin(path, fields).await?;
        if reply.status != StatusCode::UNPROCESSABLE_ENTITY
            || !reply.html.contains(message)
        {
            return Err(format!(
                "{path} answered {}, not {message:?}: {}",
                reply.status, reply.html
            )
            .into());
        }
        Ok(reply.html)
    }
}

/// Guild 12 with Pro, the bot and the admin above role 31.
async fn rewards_harness(pool: PgPool) -> TestResult<Harness> {
    let app = harness(pool, |base| base).await?;
    app.default_bot(APP_ID, Slot::Zayden, ZAYDEN_BOT).await?;
    app.counting_guild(12, true).await?;
    app.mock_reward_roles();
    app.mock_hierarchy(12, &["32"], &["32"]);
    Ok(app)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_rewards_page_adds_and_removes_milestone_roles(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = rewards_harness(pool.clone()).await.unwrap();

    let empty = app.page(REWARDS).await.unwrap();
    for text in [
        REWARDS_TITLE,
        "Give roles for reaching a goal or topping a board, and keep boards posted in a channel.",
        "No milestone roles yet.",
        "No winner rewards yet.",
        "No live boards yet.",
        r#"id="rewards-milestones""#,
        r#"id="rewards-winners""#,
        r#"id="rewards-live""#,
        r#"id="rewards-results""#,
        "Members who already reached the goal get the role within a few minutes. Accounts younger than 7 days have to wait.",
        "Weeks end on Monday at 00:00 UTC, months on the first. The role moves to the new winners. An all-time role follows the board every 10 minutes.",
        "Zayden keeps one message per board up to date, at most 3 per server. Removing a board also deletes its message.",
    ] {
        assert!(empty.contains(text), "{text}: {empty}");
    }
    assert!(!empty.contains(r#"<nav aria-label="Bot">"#), "{empty}");
    assert!(!empty.contains(">@Admins<"), "{empty}");

    let added = app
        .rewarded(
            "add-milestone",
            &milestone_fields("12", "zayden", "counting.counts", "100", "30"),
            "rewards-milestones",
        )
        .await
        .unwrap();
    assert_eq!(app.rules(12, Slot::Zayden).await.unwrap(), [
        "counting.counts/100/30"
    ]);
    assert!(
        app.queued(APP_ID, milestones::tasks::SYNC).await.unwrap(),
        "no sync queued"
    );
    for text in ["Milestone role added.", "100 counts", "@Member", "Keeps it"] {
        assert!(added.html.contains(text), "{text}: {}", added.html);
    }
    assert!(!added.html.contains("Paused"), "{}", added.html);

    app.refused(
        &member_route("add-milestone"),
        &milestone_fields("12", "zayden", "counting.counts", "100", "30"),
        "that is already set up",
    )
    .await
    .unwrap();

    app.app.modules.set(12, Slot::Zayden, "counting", false).await.unwrap();
    let paused = app.page(REWARDS).await.unwrap();
    assert!(paused.contains("Paused: turned off for this server"), "{paused}");

    let id = milestones::rules::list(&pool, 12, Slot::Zayden).await.unwrap()[0]
        .id
        .to_string();
    sqlx::query!("DELETE FROM scheduled_tasks").execute(&pool).await.unwrap();
    let removed = app
        .rewarded(
            "remove-milestone",
            &[("guild", "12"), ("bot", "zayden"), ("id", &id)],
            "rewards-milestones",
        )
        .await
        .unwrap();
    assert!(removed.html.contains("Milestone role removed."), "{}", removed.html);
    assert_eq!(app.rules(12, Slot::Zayden).await.unwrap(), Vec::<String>::new());
    assert!(
        app.queued(APP_ID, milestones::tasks::SYNC).await.unwrap(),
        "no sync queued after the removal"
    );

    app.refused(
        &member_route("remove-milestone"),
        &[("guild", "12"), ("bot", "zayden"), ("id", &id)],
        "that no longer exists",
    )
    .await
    .unwrap();

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_rewards_page_adds_and_removes_winner_rewards(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = rewards_harness(pool.clone()).await.unwrap();

    let added = app
        .rewarded(
            "add-podium",
            &winner_fields("12", "counting.users:month", "21", "30", "22"),
            "rewards-winners",
        )
        .await
        .unwrap();
    let id = app.winner_rules(12).await.unwrap()[0];
    assert!(
        app.queued(APP_ID, leaderboard::tasks::GUILD).await.unwrap(),
        "no run queued"
    );
    for text in [
        "Winner reward added.",
        "Top counters \u{b7} every month in #chat",
        "#bots",
        "None yet",
        "@Member",
    ] {
        assert!(added.html.contains(text), "{text}: {}", added.html);
    }

    for (place, user, value) in
        [(1_i16, 41_i64, 1200_i64), (2, 43, 9), (3, 44, 8), (4, 45, 7), (5, 46, 6)]
    {
        sqlx::query!(
            "INSERT INTO podium_results
                 (rule, period_start, place, guild_id, slot, board, period, user_id, value)
             VALUES ($1, '2026-11-01', $2, 12, 'zayden', 'counting.users', 'month', $3, $4)",
            format!("podium:{id}"),
            place,
            user,
            value
        )
        .execute(&pool)
        .await
        .unwrap();
    }
    app.discord.get("/guilds/12/members/43", &member_with_roles(43, &[]));
    app.discord.get("/guilds/12/members/44", &member_with_roles(44, &[]));
    let won = app.page(REWARDS).await.unwrap();
    let winners = "November 2026: 1. u41 (1,200), 2. u43 (9), 3. u44 (8), 2 more";
    assert!(won.contains(winners), "{won}");

    let mut conn = pool.acquire().await.unwrap();
    zayden_app::privacy::set(&mut conn, 43, &[("leaderboards", false)])
        .await
        .unwrap();
    let private = app.page(REWARDS).await.unwrap();
    let winners = "1. u41 (1,200), 2. Hidden member (9), 3. u44 (8), 2 more";
    assert!(private.contains(winners), "{private}");
    drop(conn);

    app.rewarded(
        "add-podium",
        &winner_fields("12", "party.trivia:all", "", "31", ""),
        "rewards-winners",
    )
    .await
    .unwrap();
    let both = app.page(REWARDS).await.unwrap();
    for text in ["Trivia \u{b7} all time", "Follows the board"] {
        assert!(both.contains(text), "{text}: {both}");
    }

    let removed = app
        .rewarded(
            "remove-podium",
            &[("guild", "12"), ("bot", "zayden"), ("id", &id.to_string())],
            "rewards-winners",
        )
        .await
        .unwrap();
    assert!(removed.html.contains("Winner reward removed."), "{}", removed.html);
    assert_eq!(app.winner_rules(12).await.unwrap().len(), 1);

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_rewards_page_keeps_live_boards_and_weekly_results(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = rewards_harness(pool.clone()).await.unwrap();
    let live = || leaderboard::posts::live(&pool, 12, Slot::Zayden);
    let results = || leaderboard::posts::results(&pool, 12, Slot::Zayden);

    let added = app
        .rewarded(
            "add-live",
            &live_fields("deadlock.squad:all", "", "22"),
            "rewards-live",
        )
        .await
        .unwrap();
    let posts = live().await.unwrap();
    assert_eq!(
        (posts[0].board.as_str(), posts[0].channel_id),
        ("deadlock.squad", 22)
    );
    assert!(
        app.queued(APP_ID, leaderboard::tasks::GUILD).await.unwrap(),
        "no run queued"
    );
    for text in
        ["Live board added.", "Squad \u{b7} all time", "This server", "#bots"]
    {
        assert!(added.html.contains(text), "{text}: {}", added.html);
    }

    sqlx::query!("UPDATE board_posts SET message_id = 5 WHERE id = $1", posts[0].id)
        .execute(&pool)
        .await
        .unwrap();
    let id = posts[0].id.to_string();
    let removed = app
        .rewarded(
            "remove-live",
            &[("guild", "12"), ("bot", "zayden"), ("id", &id)],
            "rewards-live",
        )
        .await
        .unwrap();
    assert!(removed.html.contains("Live board removed."), "{}", removed.html);
    assert_eq!(live().await.unwrap(), []);
    assert!(
        app.queued(APP_ID, leaderboard::tasks::TAKE_DOWN).await.unwrap(),
        "no take-down queued"
    );

    let lottery = |channel| {
        [
            ("guild", "12"),
            ("bot", "zayden"),
            ("payout", "gambling.lotto"),
            ("results_channel_id", channel),
        ]
    };
    let saved = app
        .rewarded("save-results", &lottery("21"), "rewards-results")
        .await
        .unwrap();
    let posted = results().await.unwrap();
    assert_eq!(
        (posted[0].payout.as_str(), posted[0].channel_id),
        ("gambling.lotto", 21)
    );
    for text in ["Weekly results saved.", "Weekly Higher or Lower", "Lottery"] {
        assert!(saved.html.contains(text), "{text}: {}", saved.html);
    }
    assert!(
        saved.html.contains(r#"<option value="21" selected="">"#),
        "{}",
        saved.html
    );

    app.rewarded("save-results", &lottery(""), "rewards-results").await.unwrap();
    assert_eq!(results().await.unwrap(), []);

    app.app.modules.set(12, Slot::Zayden, "gambling", false).await.unwrap();
    let off = app.page(REWARDS).await.unwrap();
    assert!(!off.contains(r#"id="rewards-results""#), "{off}");

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_rewards_page_refuses_roles_it_may_not_hand_out(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = rewards_harness(pool.clone()).await.unwrap();
    let add = member_route("add-milestone");
    let fields = |stat, threshold, role| {
        milestone_fields("12", "zayden", stat, threshold, role)
    };
    let field = "rewards-milestone-add-role-id";

    app.app.modules.set(12, Slot::Zayden, "arcade", false).await.unwrap();
    let off = app
        .refused(
            &add,
            &fields("arcade.pie", "100", "30"),
            "pick what members have to reach",
        )
        .await
        .unwrap();
    assert_eq!(value(&off, "rewards-milestone-add-threshold"), Some("100"), "{off}");

    for (role, message) in [
        ("33", "or belongs to an integration, so Zayden can"),
        ("12", "or belongs to an integration, so Zayden can"),
        ("34", "This role is above the bot"),
        ("999", "that role is not on this server"),
    ] {
        let html = app
            .refused(&add, &fields("counting.counts", "250", role), message)
            .await
            .unwrap();
        assert_eq!(
            value(&html, "rewards-milestone-add-threshold"),
            Some("250"),
            "{role}: {html}"
        );
        assert!(field_error(&html, field).is_some(), "{role}: {html}");
    }

    app.mock_hierarchy(12, &["35"], &["30"]);
    let above = app
        .refused(
            &add,
            &fields("counting.counts", "250", "31"),
            "This role is above your highest role.",
        )
        .await
        .unwrap();
    assert!(above.contains(r#"<option value="31" selected="">"#), "{above}");
    app.refused(
        &member_route("add-podium"),
        &winner_fields("12", "party.trivia:week", "", "31", ""),
        "This role is above your highest role.",
    )
    .await
    .unwrap();
    assert_eq!(app.rules(12, Slot::Zayden).await.unwrap(), Vec::<String>::new());
    assert_eq!(app.winner_rules(12).await.unwrap(), Vec::<i64>::new());

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_rewards_page_needs_manage_roles_pro_and_channels_of_the_server(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = rewards_harness(pool.clone()).await.unwrap();
    app.counting_guild(7, false).await.unwrap();

    let unpermitted = app
        .refused(
            "/guild/7/rewards/add-milestone",
            &milestone_fields("7", "zayden", "counting.counts", "100", "30"),
            "You need the Manage Roles permission to set up roles.",
        )
        .await
        .unwrap();
    assert_eq!(
        value(&unpermitted, "rewards-milestone-add-threshold"),
        Some("100"),
        "{unpermitted}"
    );

    let free = app
        .refused(
            "/guild/7/rewards/add-podium",
            &winner_fields("7", "counting.users:month", "", "", "22"),
            "rewards on counting boards need Zayden Pro",
        )
        .await
        .unwrap();
    assert!(
        free.contains(r#"<option value="counting.users:month" selected="">"#),
        "{free}"
    );

    // Rules made while the server had Pro, or by someone with Manage Roles.
    let mut conn = pool.acquire().await.unwrap();
    let board = party::PARTY_BOARDS.boards();
    let paid = CountingBoards::new(Arc::new(CountingState::new()));
    for (board, role, period) in [
        (&board[0], Some(30), contracts::BoardPeriod::Week),
        (&paid.boards()[0], None, contracts::BoardPeriod::Month),
    ] {
        let rule = leaderboard::podium::NewRule {
            board,
            channel_id: None,
            period,
            places: 1,
            role_id: role,
            announce_channel_id: Some(22),
        };
        let added = leaderboard::podium::add(&mut conn, 7, Slot::Zayden, &rule, BY)
            .await
            .unwrap();
        assert!(matches!(added, leaderboard::podium::Added::Saved(_)));
    }
    drop(conn);
    let html = app.page("/guild/7/rewards").await.unwrap();
    assert!(html.contains("Paused until the server has Zayden Pro"), "{html}");

    let with_role = app.winner_rules(7).await.unwrap();
    let role_rule = leaderboard::podium::list(&pool, 7, Slot::Zayden)
        .await
        .unwrap()
        .into_iter()
        .find(|rule| rule.role_id.is_some())
        .unwrap()
        .id
        .to_string();
    app.refused(
        "/guild/7/rewards/remove-podium",
        &[("guild", "7"), ("bot", "zayden"), ("id", &role_rule)],
        "You need the Manage Roles permission to set up roles.",
    )
    .await
    .unwrap();
    assert_eq!(app.winner_rules(7).await.unwrap(), with_role);
    app.refused(
        "/guild/7/rewards/remove-milestone",
        &[("guild", "7"), ("bot", "zayden"), ("id", "1")],
        "You need the Manage Roles permission to set up roles.",
    )
    .await
    .unwrap();

    let foreign = app
        .refused(
            &member_route("add-live"),
            &live_fields("party.trivia:week", "", "999"),
            "that channel is not in this server",
        )
        .await
        .unwrap();
    assert!(
        foreign.contains(r#"<option value="party.trivia:week" selected="">"#),
        "{foreign}"
    );
    app.refused(
        &member_route("add-live"),
        &live_fields("party.trivia:week", "", "23"),
        "pick a text or announcement channel in this server",
    )
    .await
    .unwrap();
    app.refused(
        &member_route("add-podium"),
        &winner_fields("12", "party.trivia:week", "", "", "999"),
        "that channel is not in this server",
    )
    .await
    .unwrap();
    app.refused(
        &member_route("save-results"),
        &[
            ("guild", "12"),
            ("bot", "zayden"),
            ("payout", "gambling.lotto"),
            ("results_channel_id", "999"),
        ],
        "that channel is not in this server",
    )
    .await
    .unwrap();

    let none: [leaderboard::posts::LivePost; 0] = [];
    assert_eq!(
        leaderboard::posts::live(&pool, 12, Slot::Zayden).await.unwrap(),
        none
    );
    assert_eq!(app.winner_rules(12).await.unwrap(), Vec::<i64>::new());

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_rewards_page_stops_at_the_twenty_sixth_rule(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = rewards_harness(pool.clone()).await.unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let counts = CountingStats
        .stats()
        .iter()
        .find(|stat| stat.key == "counting.counts")
        .unwrap();
    for threshold in 1..=25 {
        let rule = milestones::rules::NewRule {
            stat: counts,
            threshold,
            role_id: 30,
            sticky: true,
        };
        let added = milestones::rules::add(&mut conn, 12, Slot::Zayden, &rule, BY)
            .await
            .unwrap();
        assert!(matches!(added, milestones::rules::Added::Saved(_)));
    }
    drop(conn);

    let full = app
        .refused(
            &member_route("add-milestone"),
            &milestone_fields("12", "zayden", "counting.counts", "26", "30"),
            "a server can have at most 25 of these; remove one first",
        )
        .await
        .unwrap();
    assert_eq!(
        value(&full, "rewards-milestone-add-threshold"),
        Some("26"),
        "{full}"
    );
    assert_eq!(app.rules(12, Slot::Zayden).await.unwrap().len(), 25);

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_rewards_of_zayden_and_maria_stay_apart(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness_with(pool.clone(), Some(MARIA_ID), |base| base).await.unwrap();
    app.default_bot(APP_ID, Slot::Zayden, ZAYDEN_BOT).await.unwrap();
    app.default_bot(MARIA_ID, Slot::Maria, MARIA_BOT).await.unwrap();
    app.counting_guild(12, false).await.unwrap();
    GuildPresence::joined(&pool, 12, MARIA_ID.cast_signed(), jiff::Timestamp::now())
        .await
        .unwrap();
    app.mock_reward_roles();
    app.mock_hierarchy(12, &["32"], &["35"]);
    app.discord.get("/guilds/12/members/901", &member_with_roles(901, &[]));
    let maria = milestone_fields("12", "maria", "party.trivia", "5", "30");
    let add = member_route("add-milestone");

    app.refused(&add, &maria, "This role is above the bot").await.unwrap();
    let page = app.page("/guild/12/rewards?bot=maria").await.unwrap();
    assert!(page.contains(r#"<nav aria-label="Bot">"#), "{page}");
    assert!(!page.contains(r#"value="counting.counts""#), "{page}");

    // Only Maria's member now sits high enough.
    app.mock_hierarchy(12, &[], &["35"]);
    app.discord.get("/guilds/12/members/901", &member_with_roles(901, &["32"]));
    let reply = app.post_admin(&add, &maria).await.unwrap();
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.html);
    assert_eq!(
        reply.location.as_deref(),
        Some("/guild/12/rewards?bot=maria#rewards-milestones")
    );
    assert_eq!(app.rules(12, Slot::Maria).await.unwrap(), ["party.trivia/5/30"]);
    assert_eq!(app.rules(12, Slot::Zayden).await.unwrap(), Vec::<String>::new());
    assert!(
        app.queued(MARIA_ID, milestones::tasks::SYNC).await.unwrap(),
        "no sync queued for Maria"
    );
    assert!(
        !app.queued(APP_ID, milestones::tasks::SYNC).await.unwrap(),
        "queued for Zayden"
    );

    let zayden = app.page(REWARDS).await.unwrap();
    assert!(zayden.contains("No milestone roles yet."), "{zayden}");
    app.refused(
        &member_route("remove-milestone"),
        &[
            ("guild", "12"),
            ("bot", "zayden"),
            (
                "id",
                &milestones::rules::list(&pool, 12, Slot::Maria).await.unwrap()[0]
                    .id
                    .to_string(),
            ),
        ],
        "that no longer exists",
    )
    .await
    .unwrap();

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_rewards_page_is_for_server_admins_only(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.counting_guild(7, false).await.unwrap();
    let fields = milestone_fields("7", "zayden", "counting.counts", "1", "30");
    let add = "/guild/7/rewards/add-milestone";

    assert!(login_redirect(&app.get("/guild/7/rewards", None).await.unwrap()));
    assert!(login_redirect(&app.post(add, &fields, None).await.unwrap()));

    let member = app.get("/guild/7/rewards", Some(MEMBER)).await.unwrap();
    assert!(member.html.contains(&rewards_load_error()), "{}", member.html);
    assert!(!member.html.contains("Milestone roles"), "{}", member.html);

    let refused = app.post(add, &fields, Some(MEMBER)).await.unwrap();
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        canonical(&refused.html).contains(&summary(
            "page",
            "Not saved",
            "you need Manage Server in this server to change this"
        )),
        "{}",
        refused.html
    );
    assert_eq!(app.rules(7, Slot::Zayden).await.unwrap(), Vec::<String>::new());

    let unknown = app.post_admin("/guild/7/rewards/nothing", &fields).await.unwrap();
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);

    app.pool.close().await;
}

const fn badge_fields<'a>(
    guild: &'a str,
    stat: &'a str,
    threshold: &'a str,
    name: &'a str,
    colour: &'a str,
) -> [(&'a str, &'a str); 6] {
    [
        ("guild", guild),
        ("bot", "zayden"),
        ("stat", stat),
        ("threshold", threshold),
        ("name", name),
        ("colour", colour),
    ]
}

async fn badge_names(
    pool: &PgPool,
    guild: i64,
    slot: Slot,
) -> TestResult<Vec<String>> {
    Ok(milestones::badges::list(pool, guild, slot)
        .await?
        .into_iter()
        .map(|badge| format!("{}/{}/{}", badge.stat, badge.threshold, badge.name))
        .collect())
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_rewards_page_adds_and_removes_badges(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = rewards_harness(pool.clone()).await.unwrap();

    let empty = app.page(REWARDS).await.unwrap();
    for text in [
        r#"id="rewards-badges""#,
        "Badges show on a member's profile card while they are at or above the goal. Only the highest badge for each goal type shows.",
        "No badges yet.",
    ] {
        assert!(empty.contains(text), "{text}: {empty}");
    }

    let added = app
        .rewarded(
            "add-badge",
            &badge_fields("12", "counting.counts", "100", "Counter", "#f59e0b"),
            "rewards-badges",
        )
        .await
        .unwrap();
    for text in [
        "Badge added.",
        "Counter",
        "100 counts",
        r#"style="background-color: #f59e0b; color: #000000""#,
    ] {
        assert!(added.html.contains(text), "{text}: {}", added.html);
    }
    let night = app
        .rewarded(
            "add-badge",
            &badge_fields("12", "counting.counts", "500", "Night", "#000000"),
            "rewards-badges",
        )
        .await
        .unwrap();
    assert!(
        night.html.contains(r#"style="background-color: #000000; color: #ffffff""#),
        "{}",
        night.html
    );

    for (fields, field, message) in [
        (
            badge_fields("12", "counting.counts", "5", "Counter", "#000000"),
            "name",
            "this server already has a badge with that name",
        ),
        (
            badge_fields("12", "counting.counts", "5", "  ", "#000000"),
            "name",
            "a badge name needs 1 to 24 characters",
        ),
        (
            badge_fields("12", "counting.counts", "5", "Dim", "red;x:y"),
            "colour",
            "pick a colour for the badge",
        ),
        (
            badge_fields("12", "counting.counts", "", "Dim", "#000000"),
            "threshold",
            "the goal must be a whole number of 1 or more",
        ),
        (
            badge_fields("12", "nope", "5", "Dim", "#000000"),
            "stat",
            "pick what members have to reach",
        ),
    ] {
        let html =
            app.refused(&member_route("add-badge"), &fields, message).await.unwrap();
        let id = format!("rewards-badge-add-{field}");
        assert_eq!(field_error(&html, &id), Some(message), "{html}");
        assert!(!html.contains("background-color: red"), "{html}");
    }
    assert_eq!(badge_names(&pool, 12, Slot::Zayden).await.unwrap(), [
        "counting.counts/100/Counter",
        "counting.counts/500/Night"
    ]);

    app.app.modules.set(12, Slot::Zayden, "counting", false).await.unwrap();
    let paused = app.page(REWARDS).await.unwrap();
    assert!(paused.contains("Paused: turned off for this server"), "{paused}");
    app.refused(
        &member_route("add-badge"),
        &badge_fields("12", "counting.counts", "5", "Dim", "#000000"),
        "pick what members have to reach",
    )
    .await
    .unwrap();

    let id = milestones::badges::list(&pool, 12, Slot::Zayden).await.unwrap()[0]
        .id
        .to_string();
    let fields = [("guild", "12"), ("bot", "zayden"), ("id", id.as_str())];
    let removed =
        app.rewarded("remove-badge", &fields, "rewards-badges").await.unwrap();
    assert!(removed.html.contains("Badge removed."), "{}", removed.html);
    assert_eq!(badge_names(&pool, 12, Slot::Zayden).await.unwrap(), [
        "counting.counts/500/Night"
    ]);
    app.refused(&member_route("remove-badge"), &fields, "that no longer exists")
        .await
        .unwrap();

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn badges_need_an_admin_of_their_server_and_no_role_permission(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = rewards_harness(pool.clone()).await.unwrap();
    app.counting_guild(7, false).await.unwrap();
    let path = "/guild/7/rewards/add-badge";
    let fields = badge_fields("7", "counting.counts", "10", "Ten", "#f59e0b");

    for cookie in [None, Some(MEMBER)] {
        app.post(path, &fields, cookie).await.unwrap();
    }
    assert_eq!(
        badge_names(&pool, 7, Slot::Zayden).await.unwrap(),
        Vec::<String>::new()
    );

    let added = app.post_admin(path, &fields).await.unwrap();
    assert_eq!(added.location.as_deref(), Some("/guild/7/rewards#rewards-badges"));
    let id = milestones::badges::list(&pool, 7, Slot::Zayden).await.unwrap()[0]
        .id
        .to_string();

    app.refused(
        &member_route("remove-badge"),
        &[("guild", "12"), ("bot", "zayden"), ("id", &id)],
        "that no longer exists",
    )
    .await
    .unwrap();
    assert_eq!(badge_names(&pool, 7, Slot::Zayden).await.unwrap(), [
        "counting.counts/10/Ten"
    ]);

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn verified_is_a_goal_that_takes_no_number(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    const HELP: &str = "Leave blank for Verified.";
    const KEPT: &str = "The Verified role stays with members who leave and come back, even before they verify again.";
    let pool = test_pool(options, connect).await.unwrap();
    let app = rewards_harness(pool.clone()).await.unwrap();

    let page = app.page(REWARDS).await.unwrap();
    for text in [HELP, KEPT, r#"<option value="verify.verified">Verified</option>"#]
    {
        assert!(page.contains(text), "{text}: {page}");
    }
    for form in ["rewards-milestone-add", "rewards-badge-add"] {
        let goal = element(&page, "input", &format!("{form}-threshold"))
            .unwrap_or_default();
        assert!(goal.contains(r#"type="number""#), "{form}: {goal}");
        assert!(!goal.contains("required"), "{form}: {goal}");
    }

    for (threshold, role) in [("", "30"), ("500", "31")] {
        app.rewarded(
            "add-milestone",
            &milestone_fields("12", "zayden", "verify.verified", threshold, role),
            "rewards-milestones",
        )
        .await
        .unwrap();
    }
    assert_eq!(app.rules(12, Slot::Zayden).await.unwrap(), [
        "verify.verified/1/30",
        "verify.verified/1/31"
    ]);
    app.rewarded(
        "add-badge",
        &badge_fields("12", "verify.verified", "", "Trusted", "#22c55e"),
        "rewards-badges",
    )
    .await
    .unwrap();
    assert_eq!(badge_names(&pool, 12, Slot::Zayden).await.unwrap(), [
        "verify.verified/1/Trusted"
    ]);

    let refused = app
        .refused(
            &member_route("add-milestone"),
            &milestone_fields("12", "zayden", "counting.counts", "", "30"),
            "the goal must be a whole number of 1 or more",
        )
        .await
        .unwrap();
    assert_eq!(
        field_error(&refused, "rewards-milestone-add-threshold"),
        Some("the goal must be a whole number of 1 or more"),
        "{refused}"
    );

    app.app.modules.set(12, Slot::Zayden, "verify", false).await.unwrap();
    let off = app.page(REWARDS).await.unwrap();
    for text in [HELP, KEPT, r#"<option value="verify.verified">"#] {
        assert!(!off.contains(text), "{text}: {off}");
    }
    assert!(off.contains("Paused: turned off for this server"), "{off}");

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_rewards_page_states_the_servers_own_account_age(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let app = rewards_harness(pool.clone()).await.unwrap();
    let queued =
        "Members who already reached the goal get the role within a few minutes.";

    for (days, wait) in [
        (1, " Accounts younger than 1 day have to wait."),
        (30, " Accounts younger than 30 days have to wait."),
        (0, ""),
    ] {
        RewardRules { min_account_days: days, min_member_days: 0 }
            .save(&mut pool.acquire().await.unwrap(), 12, BY)
            .await
            .unwrap();
        let page = app.page(REWARDS).await.unwrap();
        let note = format!(r#"<p class="field-hint">{queued}{wait}</p>"#);
        assert!(page.contains(&note), "{days}: {page}");
    }

    app.pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_levels_page_saves_what_activities_pay(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    const SAVE: &str = "/guild/7/levels/save-xp-sources";
    let pool = test_pool(options, connect).await.unwrap();
    let app = harness(pool.clone(), |base| base).await.unwrap();
    app.guild_directory(7);
    let fields = |voice: &'static str| {
        let mut fields = vec![("guild", "7")];
        fields.extend(XpSource::ALL.map(|source| (source.key(), "100")));
        for field in &mut fields {
            match field.0 {
                "voice" => field.1 = voice,
                "chess" => field.1 = "0",
                _ => {},
            }
        }
        fields
    };

    let page = app.page("/guild/7/levels").await.unwrap();
    for text in [
        "XP from activities",
        "Members also earn XP for these. 100 pays the full amount and 0 turns it off. The more someone does in a day, the less each one is worth.",
        "No-XP channels count for everything except voice time.",
        "20 XP for each",
        "2 XP a minute",
    ] {
        assert!(page.contains(text), "{text}: {page}");
    }
    for source in XpSource::ALL {
        let id = format!("xp-sources-save-{}", source.key());
        let input = element(&page, "input", &id).unwrap_or_default();
        for attr in [r#"type="number""#, r#"min="0""#, r#"max="100""#] {
            assert!(input.contains(attr), "{id} {attr}: {input}");
        }
        assert_eq!(value(&page, &id), Some("100"), "{id}");
        assert!(page.contains(source.label()), "{}", source.label());
    }

    for cookie in [None, Some(MEMBER)] {
        app.post(SAVE, &fields("50"), cookie).await.unwrap();
    }
    for bad in ["101", "-1", "1.5", ""] {
        let reply = app.post_admin(SAVE, &fields(bad)).await.unwrap();
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad:?}");
        assert_eq!(
            field_error(&reply.html, "xp-sources-save-voice"),
            Some("Voice time must be a whole number from 0 to 100"),
            "{bad:?}: {}",
            reply.html
        );
        assert_eq!(value(&reply.html, "xp-sources-save-voice"), Some(bad));
        assert_eq!(value(&reply.html, "xp-sources-save-chess"), Some("0"));
    }
    let stored = levels::percentages(&pool, 7).await.unwrap();
    assert!(stored.iter().all(|(_, percent)| *percent == 100), "{stored:?}");

    let saved = app.post_admin(SAVE, &fields("50")).await.unwrap();
    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.html);
    assert_eq!(saved.location.as_deref(), Some("/guild/7/levels#xp-sources"));
    for (source, percent) in levels::percentages(&pool, 7).await.unwrap() {
        let wanted = match source {
            XpSource::Voice => 50,
            XpSource::Chess => 0,
            XpSource::Trivia
            | XpSource::Arcade
            | XpSource::Jellyfin
            | XpSource::Counting
            | XpSource::Ticket
            | XpSource::Suggestion => 100,
        };
        assert_eq!(percent, wanted, "{source:?}");
    }
    let shown = app.follow(&saved).await.unwrap();
    assert_eq!(
        bar_flash(&shown.html, "xp-sources"),
        Some("XP from activities saved."),
        "{}",
        shown.html
    );
    assert_eq!(bar_flash(&shown.html, "reward-rules"), None);
    assert_eq!(value(&shown.html, "xp-sources-save-voice"), Some("50"));
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_levels_page_saves_who_can_earn_rewards(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    const SAVE: &str = "/guild/12/levels/save-reward-rules";
    let pool = test_pool(options, connect).await.unwrap();
    let app = rewards_harness(pool.clone()).await.unwrap();
    let fields = |account: &'static str, member: &'static str| {
        [("guild", "12"), ("min_account_days", account), ("min_member_days", member)]
    };
    let stored = || async {
        let rules = RewardRules::load(&pool, 12).await.unwrap();
        (rules.min_account_days, rules.min_member_days)
    };

    let page = app.page("/guild/12/levels").await.unwrap();
    for text in [
        "Who can earn rewards",
        "Keeps throwaway accounts from collecting XP and roles.",
        "Account age in days",
        "For XP from activities, winner roles and milestone roles. Coins always need 7 days.",
        "Days in this server",
        "Only for XP from activities.",
    ] {
        assert!(page.contains(text), "{text}: {page}");
    }
    assert_eq!(value(&page, "reward-rules-save-min-account-days"), Some("7"));
    assert_eq!(value(&page, "reward-rules-save-min-member-days"), Some("0"));

    app.rewarded(
        "add-milestone",
        &milestone_fields("12", "zayden", "counting.counts", "10", "30"),
        "rewards-milestones",
    )
    .await
    .unwrap();
    let queued = ScheduledTasks::claim_due(
        &pool,
        APP_ID.cast_signed(),
        &[milestones::tasks::SYNC],
        10,
    )
    .await
    .unwrap();
    for task in &queued {
        ScheduledTasks::complete(&pool, task).await.unwrap();
    }
    assert!(!app.queued(APP_ID, milestones::tasks::SYNC).await.unwrap());

    for (account, member, field) in [
        ("366", "0", "min-account-days"),
        ("-1", "0", "min-account-days"),
        ("7", "1.5", "min-member-days"),
        ("7", "", "min-member-days"),
    ] {
        let reply = app.post_admin(SAVE, &fields(account, member)).await.unwrap();
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        let id = format!("reward-rules-save-{field}");
        assert_eq!(
            field_error(&reply.html, &id),
            Some("enter a whole number of days from 0 to 365"),
            "{account:?} {member:?}: {}",
            reply.html
        );
    }
    app.post(SAVE, &fields("1", "1"), None).await.unwrap();
    assert_eq!(stored().await, (7, 0));

    let raised = app.post_admin(SAVE, &fields("30", "2")).await.unwrap();
    assert_eq!(raised.status, StatusCode::SEE_OTHER, "{}", raised.html);
    assert_eq!(raised.location.as_deref(), Some("/guild/12/levels#reward-rules"));
    assert_eq!(stored().await, (30, 2));
    assert!(!app.queued(APP_ID, milestones::tasks::SYNC).await.unwrap());

    let lowered = app.post_admin(SAVE, &fields("0", "2")).await.unwrap();
    assert_eq!(lowered.status, StatusCode::SEE_OTHER, "{}", lowered.html);
    assert_eq!(stored().await, (0, 2));
    assert!(app.queued(APP_ID, milestones::tasks::SYNC).await.unwrap());
    let shown = app.follow(&lowered).await.unwrap();
    assert_eq!(
        bar_flash(&shown.html, "reward-rules"),
        Some("Reward rules saved."),
        "{}",
        shown.html
    );

    app.pool.close().await;
}
