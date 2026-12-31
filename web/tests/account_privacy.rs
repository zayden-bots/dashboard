//! `/account/privacy` through the app router, against Postgres. Sessions and
//! server lists come from seeded caches, so no case reaches Discord.

use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use contracts::StatSource;
use http_body_util::BodyExt;
use milestones::badges::{self, NewBadge};
use profile::privacy::features;
use secrecy::SecretString;
use sqlx::PgPool;
use ticket::{GuildId, UserId};
use topcoat::asset::{AssetBundle, RouterBuilderAssetExt};
use topcoat::router::request::Request;
use topcoat::router::response::Response;
use topcoat::router::{Body, Router, StatusCode, header};
use twilight_model::guild::Permissions;
use twilight_model::id::Id;
use twilight_model::user::CurrentUserGuild;
use web::components::brand::LOGO;
use web::document::{PENDING_SUBMIT, STYLESHEET};
use web::privacy::capabilities;
use web::state::{SessionIdentity, WebState};
use zayden_app::applications::{ApplicationStore, NewApplication, Slot};
use zayden_app::config::BotConfig;
use zayden_app::guilds::GuildPresence;
use zayden_app::mod_log::Editor;
use zayden_app::state::AppState as ZaydenAppState;
use zayden_app::stats::{self, Bump, StatDef};

type TestResult<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

const BY: Editor = Editor { user: 5, slot: Slot::Zayden };
const MEMBER: &str = "session=member-token";
const USER_ID: i64 = 41;
const FORM: &str = "application/x-www-form-urlencoded";
const PAGE: &str = "/account/privacy";
const PREVIEW: &str = "/account/privacy?server=7";
const APP_ID: i64 = 1;
const SERVED_GUILD: i64 = 7;
const UNSERVED_GUILD: i64 = 8;
const SWITCH: &str = r#"role="switch""#;
const PICK: &str = "Pick one of your servers.";
const EMPTY: &str = "Nothing to show yet.";

fn bundle_dir() -> TestResult<PathBuf> {
    static DIR: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    DIR.get_or_init(|| write_bundle().map_err(|e| e.to_string()))
        .clone()
        .map_err(Into::into)
}

fn write_bundle() -> TestResult<PathBuf> {
    let dir = std::env::temp_dir()
        .join(format!("web-privacy-assets-{}", std::process::id()));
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
        zayden_id: APP_ID.cast_unsigned(),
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

fn member_guild(id: i64, name: &str) -> CurrentUserGuild {
    CurrentUserGuild {
        id: Id::new(id.cast_unsigned()),
        name: name.to_owned(),
        icon: None,
        owner: false,
        permissions: Permissions::empty(),
        features: Vec::new(),
    }
}

struct Answer {
    status: StatusCode,
    html: String,
    location: Option<String>,
    cookies: Vec<String>,
}

struct Harness {
    router: Router,
    app: Arc<ZaydenAppState>,
}

impl Harness {
    async fn send(&self, request: Request<Body>) -> TestResult<Answer> {
        let response: Response = self.router.handle(request).await;
        let status = response.status();
        let location = response
            .headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let cookies = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok().map(str::to_owned))
            .collect();
        let bytes = response.into_body().collect().await?.to_bytes();

        Ok(Answer {
            status,
            html: String::from_utf8(bytes.to_vec())?,
            location,
            cookies,
        })
    }

    async fn get(&self, path: &str, cookie: Option<&str>) -> TestResult<Answer> {
        let mut request = Request::get(path);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        self.send(request.body(Body::empty())?).await
    }

    async fn page(&self, path: &str) -> TestResult<String> {
        let reply = self.get(path, Some(MEMBER)).await?;
        if reply.status != StatusCode::OK {
            return Err(format!("{path} answered {}", reply.status).into());
        }
        Ok(reply.html)
    }

    async fn post(
        &self,
        path: &str,
        cookie: Option<&str>,
        fields: &[(&str, &str)],
    ) -> TestResult<Answer> {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(fields)
            .finish();
        let mut request = Request::post(path).header(header::CONTENT_TYPE, FORM);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        self.send(request.body(Body::from(body))?).await
    }

    /// The choices the member has stored.
    async fn saved(&self) -> TestResult<BTreeMap<String, bool>> {
        Ok(zayden_app::privacy::choices(&self.app.db, USER_ID)
            .await?
            .into_iter()
            .collect())
    }

    async fn choose(&self, key: &str, on: bool) -> TestResult {
        let mut conn = self.app.db.acquire().await?;
        zayden_app::privacy::set(&mut conn, USER_ID, &[(key, on)]).await?;
        Ok(())
    }
}

async fn harness(pool: &PgPool) -> TestResult<Harness> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let config = config();
    let app = Arc::new(ZaydenAppState::new(pool.clone(), &config));
    let state = WebState::new(Arc::clone(&app), &config)?;
    state
        .sessions
        .insert("member-token".to_owned(), SessionIdentity {
            user_id: USER_ID,
            access_token: "member-token-access".to_owned(),
        })
        .await;
    state
        .discord
        .user_guilds
        .insert(
            USER_ID,
            Arc::from([
                member_guild(SERVED_GUILD, "Served"),
                member_guild(UNSERVED_GUILD, "Unserved"),
            ]),
        )
        .await;

    let base =
        web::router().assets(AssetBundle::load_dir(bundle_dir()?)?).with(state);
    Ok(Harness { router: base.build(), app })
}

async fn served(pool: &PgPool) -> TestResult<Harness> {
    ApplicationStore::register_default(pool, &NewApplication {
        application_id: APP_ID,
        slot: Slot::Zayden,
        bot_user_id: 10,
        name: "Zayden",
        avatar: None,
    })
    .await?;
    GuildPresence::joined(pool, SERVED_GUILD, APP_ID, jiff::Timestamp::now())
        .await?;
    harness(pool).await
}

/// Each switch of the form, by feature key, with whether it is on.
fn switches(html: &str) -> Vec<(String, bool)> {
    html.split("<input")
        .skip(1)
        .filter_map(|rest| rest.split_once('>').map(|(tag, _)| tag))
        .filter(|tag| tag.contains(r#" name="on""#))
        .filter_map(|tag| {
            let (_, value) = tag.split_once(r#" value=""#)?;
            let (key, _) = value.split_once('"')?;
            Some((key.to_owned(), tag.contains(r#" checked="""#)))
        })
        .collect()
}

/// What the browser posts for the page `html`, after `flip` was clicked.
fn submitted(html: &str, flip: &[&str]) -> Vec<(&'static str, String)> {
    switches(html)
        .into_iter()
        .flat_map(|(key, was)| {
            let on = was != flip.contains(&key.as_str());
            let ticked = on.then(|| ("on", key.clone()));
            ticked.into_iter().chain([("was", format!("{key}={was}"))])
        })
        .collect()
}

fn borrowed<'a>(fields: &'a [(&'static str, String)]) -> Vec<(&'a str, &'a str)> {
    fields.iter().map(|(name, value)| (*name, value.as_str())).collect()
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_signed_out_visitor_is_sent_to_discord_and_back(pool: PgPool) {
    let app = served(&pool).await.unwrap();

    for (path, next) in
        [(PAGE, "%2Faccount%2Fprivacy"), (PREVIEW, "%2Faccount%2Fprivacy%3Fserver")]
    {
        let reply = app.get(path, None).await.unwrap();

        assert_eq!(reply.status, StatusCode::SEE_OTHER, "{path}");
        assert_eq!(reply.location.as_deref(), Some("/auth/discord"), "{path}");
        assert!(
            reply
                .cookies
                .iter()
                .any(|cookie| cookie.starts_with(&format!("login_next={next}"))),
            "{path}: {:?}",
            reply.cookies
        );
    }

    let posted =
        app.post(PAGE, None, &[("was", "leaderboards=true")]).await.unwrap();
    assert_eq!(posted.location.as_deref(), Some("/auth/discord"));
    assert_eq!(app.saved().await.unwrap(), BTreeMap::new());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn every_choice_is_shown_once_as_it_is_saved(pool: PgPool) {
    let app = served(&pool).await.unwrap();
    app.choose("leaderboards", false).await.unwrap();
    app.choose("profile.levels", false).await.unwrap();

    let html = app.page(PAGE).await.unwrap();

    let offered = features(&capabilities(&app.app, Slot::Zayden));
    let changed =
        HashMap::from([("leaderboards", false), ("profile.levels", false)]);
    let wanted: Vec<(String, bool)> = offered
        .iter()
        .map(|feature| {
            let on = changed.get(feature.key).copied().unwrap_or(feature.default);
            (feature.key.to_owned(), on)
        })
        .collect();
    assert_eq!(switches(&html), wanted);
    for feature in &offered {
        for text in [feature.label, feature.description] {
            let escaped = text.replace('"', "&quot;");
            assert!(html.contains(text) || html.contains(&escaped), "{text}");
        }
    }
    for key in ["profile.levels", "profile.badges", "jellyfin.trivia"] {
        assert!(wanted.iter().any(|(found, _)| found == key), "{key}");
    }
    for text in [
        "These apply in every server. What is off stays private.",
        "<legend>Your profile card</legend>",
        "<legend>Leaderboards</legend>",
        "<legend>Messages</legend>",
        "<legend>Watch history</legend>",
        r#"<a href="/account">Back to linked accounts</a>"#,
    ] {
        assert!(html.contains(text), "{text}: {html}");
    }

    let account = app.page("/account").await.unwrap();
    assert!(account.contains(r#"href="/account/privacy""#), "{account}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn maria_offers_no_choice_that_zayden_lacks(pool: PgPool) {
    let app = harness(&pool).await.unwrap();

    let zayden = features(&capabilities(&app.app, Slot::Zayden));
    let maria = features(&capabilities(&app.app, Slot::Maria));

    assert_ne!(maria.len(), 0);
    for feature in maria {
        assert!(zayden.contains(&feature), "{}", feature.key);
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn saving_changes_only_what_differs_from_the_page_shown(pool: PgPool) {
    let app = served(&pool).await.unwrap();
    let first = app.page(PAGE).await.unwrap();

    let fields = submitted(&first, &["leaderboards"]);
    let saved = app.post(PAGE, Some(MEMBER), &borrowed(&fields)).await.unwrap();

    assert_eq!(saved.status, StatusCode::SEE_OTHER, "{}", saved.html);
    assert_eq!(saved.location.as_deref(), Some(PAGE));
    let only = BTreeMap::from([("leaderboards".to_owned(), false)]);
    assert_eq!(app.saved().await.unwrap(), only);
    let flash = saved
        .cookies
        .iter()
        .find_map(|cookie| {
            cookie.starts_with("flash=").then(|| cookie.split(';').next())?
        })
        .unwrap();
    let after =
        app.get(PAGE, Some(&format!("{MEMBER}; {flash}"))).await.unwrap().html;
    assert!(after.contains("Privacy settings saved."), "{after}");

    app.choose("direct_messages", false).await.unwrap();
    app.choose("leaderboards", true).await.unwrap();
    let stale = submitted(&first, &[]);
    app.post(PAGE, Some(MEMBER), &borrowed(&stale)).await.unwrap();
    assert_eq!(
        app.saved().await.unwrap(),
        BTreeMap::from([
            ("direct_messages".to_owned(), false),
            ("leaderboards".to_owned(), true),
        ])
    );
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn unknown_keys_and_other_fields_change_nothing(pool: PgPool) {
    let app = served(&pool).await.unwrap();

    for (path, kept) in [
        (PREVIEW, PREVIEW),
        ("/account/privacy?server=8", PAGE),
        ("/account/privacy?server=nope", PAGE),
    ] {
        let reply = app
            .post(path, Some(MEMBER), &[
                ("on", "made.up"),
                ("was", "made.up=false"),
                ("was", "leaderboards=maybe"),
                ("was", "profile.levels"),
                ("user_id", "43"),
            ])
            .await
            .unwrap();

        assert_eq!(reply.status, StatusCode::SEE_OTHER, "{path}");
        assert_eq!(reply.location.as_deref(), Some(kept), "{path}");
    }

    assert_eq!(app.saved().await.unwrap(), BTreeMap::new());
    app.post(PAGE, Some(MEMBER), &[("user_id", "43"), ("was", "leaderboards=true")])
        .await
        .unwrap();
    assert_eq!(
        app.saved().await.unwrap(),
        BTreeMap::from([("leaderboards".to_owned(), false)])
    );
    assert!(zayden_app::privacy::choices(&pool, 43).await.unwrap().is_empty());
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn the_preview_shows_a_section_only_while_it_is_on(pool: PgPool) {
    const LEVEL: &str = r#"<h3 class="m-0 text-[15px] font-semibold">Level</h3>"#;
    let app = served(&pool).await.unwrap();

    let nothing = app.page(PREVIEW).await.unwrap();
    assert!(nothing.contains(EMPTY), "{nothing}");

    levels::award_message(
        &pool,
        &capabilities(&app.app, Slot::Zayden),
        Slot::Zayden,
        GuildId::new(7),
        UserId::new(41),
        levels::MessageXp::new(20),
    )
    .await
    .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    stats::bump(&mut conn, Slot::Zayden, Some(SERVED_GUILD), "arcade:1", &[Bump {
        user: USER_ID,
        stat: StatDef::counter("arcade.pie"),
        amount: 12,
    }])
    .await
    .unwrap();
    let pie = arcade::ARCADE_STATS
        .stats()
        .iter()
        .find(|stat| stat.key == "arcade.pie")
        .unwrap();
    badges::add(
        &mut conn,
        &NewBadge {
            guild: SERVED_GUILD,
            slot: Slot::Zayden,
            stat: pie,
            threshold: 10,
            name: "<Baker>",
            colour: 0x00f5_9e0b,
        },
        BY,
    )
    .await
    .unwrap();
    drop(conn);

    let shown = app.page(PREVIEW).await.unwrap();
    for text in [
        LEVEL,
        r#"<p class="m-0">Level 0 (20 / "#,
        "<progress ",
        r#"<dt class="text-text-2">XP</dt><dd class="m-0 wrap-anywhere">20</dd>"#,
        "12 pts",
        r#"style="background-color: #f59e0b; color: #000000">&lt;Baker"#,
    ] {
        assert!(shown.contains(text), "{text}: {shown}");
    }
    assert!(!shown.contains(EMPTY), "{shown}");
    assert!(!shown.contains("<Baker>"), "{shown}");
    assert!(shown.contains(r#"<option value="7" selected="">Served</option>"#));
    assert!(shown.contains(r#"action="/account/privacy?server=7""#), "{shown}");

    app.choose("profile.levels", false).await.unwrap();
    let hidden = app.page(PREVIEW).await.unwrap();
    assert!(!hidden.contains(LEVEL), "{hidden}");
    assert!(!hidden.contains("<progress "), "{hidden}");
    assert!(hidden.contains("12 pts"), "{hidden}");

    app.choose("profile.levels", true).await.unwrap();
    let back = app.page(PREVIEW).await.unwrap();
    assert!(back.contains(LEVEL), "{back}");
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn only_a_server_of_theirs_with_a_bot_is_loaded(pool: PgPool) {
    let app = served(&pool).await.unwrap();

    let none = app.page(PAGE).await.unwrap();
    assert!(none.contains("What others see"), "{none}");
    assert!(none.contains(r#"<option value="7">Served</option>"#), "{none}");
    assert!(!none.contains("Unserved"), "{none}");
    for text in [PICK, EMPTY] {
        assert!(!none.contains(text), "{text}: {none}");
    }

    for server in [UNSERVED_GUILD.to_string(), "999".to_owned(), "abc".to_owned()] {
        let html = app.page(&format!("{PAGE}?server={server}")).await.unwrap();

        assert!(html.contains(PICK), "{server}: {html}");
        assert!(!html.contains(EMPTY), "{server}: {html}");
        assert!(!html.contains("Unknown ("), "{server}: {html}");
        assert!(html.contains(r#"action="/account/privacy""#), "{server}: {html}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn choices_that_cant_be_read_show_no_switches(pool: PgPool) {
    let app = served(&pool).await.unwrap();
    // Reverts 0102 and everything after it, so the privacy table is gone.
    schema::MIGRATOR.undo(&pool, 101).await.unwrap();

    let html = app.page(PREVIEW).await.unwrap();

    assert!(!html.contains(SWITCH), "{html}");
    for text in [
        "Your privacy settings couldn't be loaded.",
        "Your profile couldn't be loaded.",
    ] {
        assert!(html.contains(text), "{text}: {html}");
    }
}

#[sqlx::test(migrator = "schema::MIGRATOR")]
async fn a_closed_database_shows_no_switches(pool: PgPool) {
    let app = served(&pool).await.unwrap();
    pool.close().await;

    let html = app.page(PREVIEW).await.unwrap();

    assert!(!html.contains(SWITCH), "{html}");
    for text in [
        "Your privacy settings couldn't be loaded.",
        "Your servers couldn't be loaded.",
    ] {
        assert!(html.contains(text), "{text}: {html}");
    }
}
