use std::error::Error;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use contracts::StatSource;
use counting::stats::CountingStats;
use milestones::badges::{self, NewBadge};
use secrecy::SecretString;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use topcoat::asset::{AssetBundle, RouterBuilderAssetExt};
use topcoat::router::request::Request;
use topcoat::router::{Body, Router, StatusCode, header};
use twilight_model::guild::Permissions;
use twilight_model::id::Id;
use twilight_model::user::CurrentUserGuild;
use web::components::brand::LOGO;
use web::document::{PENDING_SUBMIT, STYLESHEET};
use web::state::{DiscordState, SessionIdentity, WebState};
use zayden_app::applications::{ApplicationStore, NewApplication, Slot};
use zayden_app::config::BotConfig;
use zayden_app::guilds::GuildPresence;
use zayden_app::mod_log::{Choice, Editor, LOG_TASK, LogPayload, Source, choose};
use zayden_app::modules::ModuleStore;
use zayden_app::parents::ensure_guild;
use zayden_app::state::AppState as ZaydenAppState;
use zayden_app::tasks::ScheduledTasks;

type TestResult<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

const MANAGER: &str = "session=manager-token";
const MANAGER_ID: i64 = 41;
const FORM: &str = "application/x-www-form-urlencoded";
const GUILD: i64 = 7;
const ZAYDEN_APP: i64 = 1;
const MARIA_APP: i64 = 3;
const SEEDER: Editor = Editor { user: 5, slot: Slot::Zayden };
const TEST_POOL_CONNECTIONS: u32 = 2;

fn bundle_dir() -> TestResult<PathBuf> {
    static DIR: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    DIR.get_or_init(|| write_bundle().map_err(|e| e.to_string()))
        .clone()
        .map_err(Into::into)
}

fn write_bundle() -> TestResult<PathBuf> {
    let dir = std::env::temp_dir()
        .join(format!("web-settings-log-assets-{}", std::process::id()));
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
        zayden_id: ZAYDEN_APP.cast_unsigned(),
        maria_id: Some(MARIA_APP.cast_unsigned()),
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

async fn test_pool(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) -> TestResult<PgPool> {
    Ok(options.max_connections(TEST_POOL_CONNECTIONS).connect_with(connect).await?)
}

async fn register(pool: &PgPool, application_id: i64, slot: Slot) -> TestResult {
    ApplicationStore::register_default(pool, &NewApplication {
        application_id,
        slot,
        bot_user_id: application_id * 10,
        name: slot.name(),
        avatar: None,
    })
    .await?;
    GuildPresence::joined(pool, GUILD, application_id, jiff::Timestamp::now())
        .await?;
    Ok(())
}

/// Both bots are in the server. Nothing is logged until `log_settings`.
async fn harness(pool: &PgPool) -> TestResult<Router> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    ensure_guild(pool, GUILD).await?;
    register(pool, ZAYDEN_APP, Slot::Zayden).await?;
    register(pool, MARIA_APP, Slot::Maria).await?;

    let config = config();
    let app = Arc::new(ZaydenAppState::new(pool.clone(), &config));
    let mut state = WebState::new(Arc::clone(&app), &config)?;
    state.discord = DiscordState {
        http: Arc::new(
            twilight_http::Client::builder()
                .token("test-bot-token".to_owned())
                .proxy("127.0.0.1:9".to_owned(), true)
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
        .insert("manager-token".to_owned(), SessionIdentity {
            user_id: MANAGER_ID,
            access_token: "manager-token-access".to_owned(),
        })
        .await;
    state
        .discord
        .user_guilds
        .insert(
            MANAGER_ID,
            Arc::from([CurrentUserGuild {
                id: Id::new(GUILD.cast_unsigned()),
                name: "Guild 7".to_owned(),
                icon: None,
                owner: false,
                permissions: Permissions::MANAGE_GUILD,
                features: Vec::new(),
            }]),
        )
        .await;

    Ok(web::router()
        .assets(AssetBundle::load_dir(bundle_dir()?)?)
        .with(state)
        .build())
}

async fn log_settings(pool: &PgPool) -> TestResult {
    let mut conn = pool.acquire().await?;
    choose(&mut conn, GUILD, Source::Settings, Choice::Channel(70)).await?;
    Ok(())
}

async fn post(router: &Router, path: &str, body: &str) -> TestResult {
    let request = Request::post(path)
        .header(header::CONTENT_TYPE, FORM)
        .header(header::COOKIE, MANAGER);
    let response = router.handle(request.body(Body::from(body.to_owned()))?).await;
    if response.status() == StatusCode::SEE_OTHER {
        Ok(())
    } else {
        Err(format!("{path} answered {}", response.status()).into())
    }
}

/// The text of every entry that waits for Zayden to post it.
async fn queued(pool: &PgPool) -> TestResult<Vec<String>> {
    let tasks = ScheduledTasks::claim_due(pool, ZAYDEN_APP, &[LOG_TASK], 10).await?;
    let mut texts = Vec::new();
    for task in &tasks {
        let entry = task.payload::<LogPayload>()?;
        let text = entry
            .message
            .pointer("/embeds/0/description")
            .and_then(|text| text.as_str())
            .ok_or("an entry without a description")?;
        texts.push(text.to_owned());
    }
    Ok(texts)
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_counting_goal_saved_on_its_page_is_logged(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let router = harness(&pool).await.unwrap();
    counting::settings::add_channel(&pool, Slot::Zayden, GUILD, 21, false, SEEDER)
        .await
        .unwrap();
    log_settings(&pool).await.unwrap();

    post(&router, "/guild/7/counting/save-goal", "guild=7&channel_id=21&goal=100")
        .await
        .unwrap();

    assert_eq!(queued(&pool).await.unwrap(), [
        "**By:** <@41> (`41`)\n**Settings:** Counting\n**Channel:** <#21>\n\n\
         **Goal:** none → 100"
    ]);

    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn an_article_removed_on_its_page_is_logged(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let router = harness(&pool).await.unwrap();
    let article = ticket::NewArticle {
        title: "Stuck at 99%",
        summary: "",
        content: "Wait.",
        category: None,
        tags: &[],
    };
    let article =
        ticket::FaqArticle::create(&pool, GUILD, article, SEEDER).await.unwrap();
    log_settings(&pool).await.unwrap();

    post(&router, &format!("/guild/7/support/faq/{}/delete", article.id), "guild=7")
        .await
        .unwrap();

    assert_eq!(queued(&pool).await.unwrap(), [
        "**By:** <@41> (`41`)\n**Settings:** FAQ articles\n\n\
         **Removed:** `Stuck at 99%`"
    ]);

    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_change_on_marias_page_is_logged_with_her_name(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let router = harness(&pool).await.unwrap();
    log_settings(&pool).await.unwrap();

    let enabled: Vec<&str> = party::PromptKind::ALL
        .into_iter()
        .filter(|kind| *kind != party::PromptKind::Dare)
        .map(party::PromptKind::as_str)
        .collect();
    let body = format!("guild=7&bot=maria&enabled={}", enabled.join("&enabled="));
    post(&router, "/guild/7/party/save-kinds", &body).await.unwrap();

    assert_eq!(queued(&pool).await.unwrap(), [
        "**By:** <@41> (`41`)\n**Settings:** Party games\n**Bot:** Maria\n\n\
         **Dare:** on → off"
    ]);

    pool.close().await;
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_badge_of_a_module_that_is_off_is_removed_with_its_goal_in_words(
    options: PgPoolOptions,
    connect: PgConnectOptions,
) {
    let pool = test_pool(options, connect).await.unwrap();
    let router = harness(&pool).await.unwrap();
    let badge = NewBadge {
        guild: GUILD,
        slot: Slot::Zayden,
        stat: &CountingStats.stats()[0],
        threshold: 100,
        name: "Counter",
        colour: 0,
    };
    let mut conn = pool.acquire().await.unwrap();
    badges::add(&mut conn, &badge, SEEDER).await.unwrap();
    drop(conn);
    ModuleStore::new(pool.clone())
        .set(GUILD, Slot::Zayden, "counting", false)
        .await
        .unwrap();
    log_settings(&pool).await.unwrap();

    let id = badges::list(&pool, GUILD, Slot::Zayden).await.unwrap()[0].id;
    let body = format!("guild=7&bot=zayden&id={id}");
    post(&router, "/guild/7/rewards/remove-badge", &body).await.unwrap();

    assert_eq!(queued(&pool).await.unwrap(), [
        "**By:** <@41> (`41`)\n**Settings:** Milestones\n\n\
         **Removed:** badge `Counter` for 100 counts"
    ]);

    pool.close().await;
}
