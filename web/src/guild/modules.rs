use std::collections::HashMap;
use std::hash::BuildHasher;

use topcoat::context::Cx;
use twilight_model::id::Id;
use zayden_app::applications::{ApplicationModules, Slot};
use zayden_app::modules::{
    self,
    Backing,
    MODULES,
    ModuleDef,
    ModuleStates,
    PASSIVE_MODULES,
};
use zayden_app::state::AppState;

use super::access::editor;
use super::dto::ModuleView;
use super::error::{GuildError, server_err};
use super::form::form_args;
use super::patreon::fetch_patreon_status;
use super::seat;
use super::youtube::fetch_youtube_status;
use crate::auth::{AuthError, app_state, guild_admin_context, supersede};

form_args! {
    ModuleToggleForm { guild, module_id, enabled }
}

impl ModuleToggleForm {
    pub fn enabled(&self) -> Result<bool, GuildError> {
        match self.enabled.as_str() {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(GuildError::InvalidField("enabled")),
        }
    }
}

const fn locked_for(module: &ModuleDef) -> Option<&'static str> {
    match module.backing {
        Backing::Derived => Some(
            "This module is switched on from its own settings page \u{2014} \
             use Configure below.",
        ),
        Backing::Commands | Backing::Settings => None,
    }
}

#[must_use]
pub fn view<S: BuildHasher>(
    module: &ModuleDef,
    states: &ModuleStates,
    settings_flags: &HashMap<&'static str, bool, S>,
) -> ModuleView {
    let enabled = match module.backing {
        Backing::Commands => states.get(module.id).copied(),
        Backing::Settings | Backing::Derived => {
            settings_flags.get(module.id).copied()
        },
    };

    ModuleView {
        id: module.id.to_string(),
        label: module.label.to_string(),
        description: module.description.to_string(),
        enabled,
        locked: locked_for(module).map(str::to_owned),
    }
}

async fn settings_flags(
    cx: &Cx,
    guild_id: i64,
) -> Result<HashMap<&'static str, bool>, GuildError> {
    let app = app_state(cx)?;

    let (ai, patreon, youtube) = tokio::try_join!(
        async { app.settings.ai.get(guild_id).await.map_err(server_err) },
        fetch_patreon_status(app, guild_id),
        fetch_youtube_status(app, guild_id),
    )?;

    let patreon_on =
        patreon.connected && !patreon.disabled && patreon.channel_id.is_some();
    let youtube_on = youtube.connected && youtube.channel_id.is_some();

    Ok(HashMap::from([
        ("ai", ai.enabled),
        ("patreon", patreon_on),
        ("youtube", youtube_on),
    ]))
}

pub async fn list_guild_modules(
    cx: &Cx,
    guild: &str,
    slot: Slot,
) -> Result<Vec<ModuleView>, GuildError> {
    let ctx = guild_admin_context(cx, guild).await?;
    let app = app_state(cx)?;
    let seat = seat::seat(app, ctx.guild_id, slot).await?;

    let (states, flags, offered) = tokio::try_join!(
        async {
            app.modules.states(ctx.guild_id, seat.slot).await.map_err(server_err)
        },
        settings_flags(cx, ctx.guild_id),
        async {
            ApplicationModules::list(&app.db, seat.application_id)
                .await
                .map_err(server_err)
        },
    )?;

    Ok(MODULES
        .iter()
        .filter(|m| offered.is_empty() || offered.iter().any(|id| id == m.id))
        .map(|m| view(m, &states, &flags))
        .collect())
}

/// A bot serving the server, and the modules it runs there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningBot {
    pub name: String,
    pub on: Vec<String>,
}

impl RunningBot {
    fn runs(&self, module: &str) -> bool {
        self.on.iter().any(|id| id == module)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overlap {
    pub module: &'static str,
    pub bots: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoXp {
    /// Run games but not levels.
    pub games: Vec<String>,
    pub levels: Vec<String>,
}

const XP_GAMES: &[&str] = &["arcade", "counting", "discover", "jellyfin", "party"];

/// The bots serving the server, in slot order.
pub async fn running_bots(
    app: &AppState,
    guild_id: i64,
) -> Result<Vec<RunningBot>, GuildError> {
    let mut profiles = seat::trusted_in_guild(app, guild_id).await?;
    profiles.sort_by_key(|profile| {
        Slot::ALL.iter().position(|slot| *slot == profile.slot)
    });

    let mut bots = Vec::new();
    for profile in profiles {
        let serving =
            app.serving.fetch(guild_id, profile.slot).await.map_err(server_err)?;
        if !serving.is_some_and(|bot| {
            bot.application_id.cast_signed() == profile.application_id
        }) {
            continue;
        }
        let mut on = ApplicationModules::list(&app.db, profile.application_id)
            .await
            .map_err(server_err)?;
        if on.is_empty() {
            continue;
        }
        let states =
            app.modules.states(guild_id, profile.slot).await.map_err(server_err)?;
        on.retain(|id| {
            let switched_off = modules::find(id)
                .is_some_and(|def| def.backing == Backing::Commands)
                && states.get(id) == Some(&false);
            !switched_off
        });

        bots.push(RunningBot { name: profile.name, on });
    }

    Ok(bots)
}

fn names_where(
    bots: &[RunningBot],
    keep: impl Fn(&RunningBot) -> bool,
) -> Vec<String> {
    bots.iter().filter(|bot| keep(bot)).map(|bot| bot.name.clone()).collect()
}

/// Passive modules that more than one bot runs.
#[must_use]
pub fn overlaps(running: &[RunningBot]) -> Vec<Overlap> {
    PASSIVE_MODULES
        .iter()
        .map(|passive| Overlap {
            module: passive.label,
            bots: names_where(running, |bot| bot.runs(passive.id)),
        })
        .filter(|overlap| overlap.bots.len() >= 2)
        .collect()
}

/// Games on a bot without levels earn nothing while another bot has levels.
#[must_use]
pub fn without_xp(running: &[RunningBot]) -> Option<NoXp> {
    let levels = names_where(running, |bot| bot.runs("levels"));
    let games = names_where(running, |bot| {
        !bot.runs("levels") && XP_GAMES.iter().any(|game| bot.runs(game))
    });

    (!levels.is_empty() && !games.is_empty()).then_some(NoXp { games, levels })
}

async fn set_settings_enabled(
    cx: &Cx,
    module_id: &str,
    guild_id: i64,
    enabled: bool,
) -> Result<(), GuildError> {
    match module_id {
        "ai" => app_state(cx)?
            .settings
            .ai
            .update(guild_id, editor(cx).await?, |row| row.enabled = enabled)
            .await
            .map(|_row| ())
            .map_err(server_err),
        _ => Err(GuildError::NoSettingsSwitch(module_id.to_owned())),
    }
}

pub async fn set_module_enabled(
    cx: &Cx,
    guild: &str,
    slot: Slot,
    module_id: &str,
    enabled: bool,
) -> Result<(), GuildError> {
    let Some(module) = modules::find(module_id) else {
        return Err(GuildError::UnknownModule);
    };

    let ctx = guild_admin_context(cx, guild).await?;
    let guild_ref = Id::new_checked(ctx.guild_id.cast_unsigned())
        .ok_or(AuthError::InvalidGuildId)?;
    let seat = seat::seat(app_state(cx)?, ctx.guild_id, slot).await?;

    let claim = supersede::claim(guild_ref, slot, module.id);
    let _turn = claim.wait_for_turn().await;

    if claim.superseded() {
        return Ok(());
    }

    match module.backing {
        Backing::Settings => {
            set_settings_enabled(cx, module.id, ctx.guild_id, enabled).await
        },
        Backing::Commands => {
            let app = app_state(cx)?;
            let offered = ApplicationModules::list(&app.db, seat.application_id)
                .await
                .map_err(server_err)?;
            if !offered.is_empty() && !offered.iter().any(|id| id == module.id) {
                return Err(GuildError::ModuleNotOffered {
                    module: module.label,
                    bot: seat.name,
                });
            }
            app.modules
                .switch(ctx.guild_id, seat.slot, module, enabled, editor(cx).await?)
                .await
                .map_err(server_err)
        },
        Backing::Derived => Err(GuildError::DerivedModule(module.label)),
    }
}
