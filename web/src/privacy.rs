use std::sync::Arc;

use contracts::{
    PrivacyFeature,
    PrivacySource,
    ProfileSection,
    Section,
    SectionCx,
    SectionInfo,
    StatSource,
};
use profile::{View, collect, privacy};
use ticket::UserId;
use twilight_model::user::CurrentUserGuild;
use zayden_app::applications::{ApplicationStore, Slot};
use zayden_app::state::AppState;
use zayden_core::{Capabilities, CapabilityBuilder, Scope};

use crate::engagement::EngagementError;
use crate::engagement::parse::{guild_ref, usable_id};
use crate::guild::seat;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    pub feature: &'static PrivacyFeature,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub id: i64,
    pub name: String,
}

/// What `slot`'s bot offers; kept in step with each module's `provide`.
#[must_use]
pub fn capabilities(app: &Arc<AppState>, slot: Slot) -> Capabilities {
    let mut caps = CapabilityBuilder::new();
    match slot {
        Slot::Zayden => offer_zayden(&mut caps),
        Slot::Maria => offer_maria(&mut caps),
    }
    caps.build(Arc::clone(app))
}

fn offer_zayden(caps: &mut CapabilityBuilder) {
    caps.offer::<dyn ProfileSection>("levels", Arc::new(levels::LevelsSection));
    caps.offer::<dyn ProfileSection>(
        "gambling",
        Arc::new(gambling::GamblingSection),
    );
    caps.offer::<dyn ProfileSection>(
        "counting",
        Arc::new(counting::CountingSection),
    );
    caps.offer::<dyn ProfileSection>("arcade", Arc::new(arcade::ArcadeSection));
    caps.offer::<dyn ProfileSection>("party", Arc::new(party::TriviaSection));
    caps.offer::<dyn ProfileSection>(
        "jellyfin",
        Arc::new(jellyfin::JellyfinSection),
    );
    caps.offer::<dyn ProfileSection>("family", Arc::new(family::FamilySection));
    caps.offer::<dyn ProfileSection>(
        "gold_star",
        Arc::new(gold_star::GoldStarSection),
    );
    caps.offer::<dyn ProfileSection>(
        "accounts",
        Arc::new(accounts::AccountsSection),
    );
    caps.offer::<dyn ProfileSection>(
        "deadlock",
        Arc::new(deadlock::DeadlockSection),
    );
    caps.offer::<dyn ProfileSection>(
        "milestones",
        Arc::new(milestones::BadgesSection),
    );
    caps.offer::<dyn ProfileSection>(
        "leaderboard",
        Arc::new(leaderboard::WinsSection),
    );

    caps.offer::<dyn PrivacySource>("jellyfin", Arc::new(jellyfin::JellyfinPrivacy));
    offer_shared_privacy(caps);

    caps.offer::<dyn StatSource>("levels", Arc::new(levels::LevelsStats));
    caps.offer::<dyn StatSource>(
        "counting",
        Arc::new(counting::stats::CountingStats),
    );
    caps.offer::<dyn StatSource>("arcade", Arc::new(arcade::ARCADE_STATS));
    caps.offer::<dyn StatSource>("party", Arc::new(party::PARTY_STATS));
    caps.offer::<dyn StatSource>("jellyfin", Arc::new(jellyfin::JELLYFIN_STATS));
    caps.offer::<dyn StatSource>("discover", Arc::new(discover::CHESS_STATS));
    caps.offer::<dyn StatSource>("verify", Arc::new(verify::VerifyStats));
}

fn offer_maria(caps: &mut CapabilityBuilder) {
    caps.offer::<dyn ProfileSection>("party", Arc::new(party::TriviaSection));
    caps.offer::<dyn ProfileSection>(
        "milestones",
        Arc::new(milestones::BadgesSection),
    );
    caps.offer::<dyn ProfileSection>(
        "leaderboard",
        Arc::new(leaderboard::WinsSection),
    );

    offer_shared_privacy(caps);

    caps.offer::<dyn StatSource>("party", Arc::new(party::PARTY_STATS));
}

fn offer_shared_privacy(caps: &mut CapabilityBuilder) {
    caps.offer::<dyn PrivacySource>(
        "leaderboard",
        Arc::new(leaderboard::LeaderboardPrivacy),
    );
    caps.offer::<dyn PrivacySource>("profile", Arc::new(privacy::DirectMessages));
}

/// Every choice a member has, in group order. Zayden offers a superset.
#[must_use]
pub fn features(app: &Arc<AppState>) -> Vec<&'static PrivacyFeature> {
    privacy::features(&capabilities(app, Slot::Zayden))
}

fn user_ref(user: i64) -> Result<UserId, EngagementError> {
    usable_id("user id", user.cast_unsigned()).map(|id| UserId::new(id.get()))
}

pub async fn load_choices(
    app: &Arc<AppState>,
    user: i64,
) -> Result<Vec<Choice>, EngagementError> {
    let saved = privacy::choices(&app.db, user_ref(user)?)
        .await
        .map_err(|error| EngagementError::Server(error.to_string()))?;

    Ok(features(app)
        .into_iter()
        .map(|feature| Choice { feature, on: privacy::is_on(feature, &saved) })
        .collect())
}

fn values<'a>(
    form: &'a [(String, String)],
    name: &'static str,
) -> impl Iterator<Item = &'a str> {
    form.iter()
        .filter(move |(field, _)| field == name)
        .map(|(_, value)| value.as_str())
}

/// Saves what differs from the page shown: `on` names the ticked features and
/// each `was` is `<key>=<true|false>`.
pub async fn save_choices(
    app: &Arc<AppState>,
    user: i64,
    form: &[(String, String)],
) -> Result<(), EngagementError> {
    let shown: Vec<_> = features(app)
        .into_iter()
        .filter_map(|feature| {
            let was = values(form, "was")
                .find_map(|was| was.strip_prefix(feature.key)?.strip_prefix('='))?;
            Some((feature, was.parse().ok()?))
        })
        .collect();
    let on: Vec<String> = values(form, "on").map(str::to_owned).collect();
    let changes = privacy::changes(&shown, &on);

    privacy::save(&app.db, user_ref(user)?, &changes)
        .await
        .map_err(|error| EngagementError::Server(error.to_string()))
}

/// The member's servers that have a bot, by name.
pub async fn servers(
    app: &AppState,
    guilds: &[CurrentUserGuild],
) -> Result<Vec<Server>, EngagementError> {
    let ids: Vec<i64> =
        guilds.iter().map(|guild| guild.id.get().cast_signed()).collect();
    let present = ApplicationStore::present_among(&app.db, &ids).await?;

    let mut servers: Vec<Server> = guilds
        .iter()
        .map(|guild| Server {
            id: guild.id.get().cast_signed(),
            name: guild.name.clone(),
        })
        .filter(|server| present.contains(&server.id))
        .collect();
    servers.sort_by_cached_key(|server| server.name.to_lowercase());

    Ok(servers)
}

/// What others see of `user` in a server, from the first bot that is in it.
pub async fn preview(
    app: &Arc<AppState>,
    guild_id: i64,
    user: i64,
) -> Result<Vec<(&'static SectionInfo, Section)>, EngagementError> {
    let Some(seat) =
        seat::seats(app, guild_id).await?.into_iter().find(|seat| seat.present)
    else {
        return Ok(Vec::new());
    };
    // Unreadable switches would otherwise pass for every module being off.
    app.modules.states(guild_id, seat.slot).await?;

    let caps = capabilities(app, seat.slot);
    let guild = guild_ref(guild_id)?;
    let scope = Scope::new(Some(guild), seat.slot);
    let sections: Vec<_> = caps
        .all::<dyn ProfileSection>(scope)
        .await
        .into_iter()
        .map(|(_, section)| section)
        .collect();
    let stats: Vec<_> = caps
        .all::<dyn StatSource>(scope)
        .await
        .into_iter()
        .map(|(_, source)| source)
        .collect();

    let cx = SectionCx {
        pool: &app.db,
        slot: seat.slot,
        guild,
        user: user_ref(user)?,
        stats: &stats,
    };
    collect(&cx, &sections, View::Public)
        .await
        .map_err(|error| EngagementError::Server(error.to_string()))
}
