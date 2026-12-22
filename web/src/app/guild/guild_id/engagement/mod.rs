use topcoat::router::segment;
mod action;
mod arcade;
mod counting;
mod discover;
mod fields;
pub mod greetings;
mod header;
mod leaderboards;
mod levels;
mod party;
mod reaction_roles;
mod rewards;
mod state;

segment!(kind: Group);

pub const LEVELS_TITLE: &str = "Levels - Zayden Dashboard";
pub const LEADERBOARDS_TITLE: &str = "Leaderboards - Zayden Dashboard";
pub const REACTION_ROLES_TITLE: &str = "Reaction roles - Zayden Dashboard";
pub const GREETINGS_TITLE: &str = "Greetings - Zayden Dashboard";
pub const PARTY_TITLE: &str = "Party games - Zayden Dashboard";
pub const ARCADE_TITLE: &str = "Arcade - Zayden Dashboard";
pub const COUNTING_TITLE: &str = "Counting - Zayden Dashboard";
pub const DISCOVER_TITLE: &str = "Discover - Zayden Dashboard";
pub const REWARDS_TITLE: &str = "Rewards - Zayden Dashboard";

#[must_use]
pub fn reaction_role_actions() -> Vec<&'static str> {
    reaction_roles::action_names()
}

#[must_use]
pub fn greeting_actions() -> Vec<&'static str> {
    greetings::action_names()
}

#[must_use]
pub fn party_actions() -> Vec<&'static str> {
    party::action_names()
}

#[must_use]
pub fn arcade_actions() -> Vec<&'static str> {
    arcade::action_names()
}

#[must_use]
pub fn counting_actions() -> Vec<&'static str> {
    counting::action_names()
}

#[must_use]
pub fn discover_actions() -> Vec<&'static str> {
    discover::action_names()
}

#[must_use]
pub fn reward_actions() -> Vec<&'static str> {
    rewards::action_names()
}
