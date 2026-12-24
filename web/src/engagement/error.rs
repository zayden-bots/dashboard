use std::fmt::Display;

use levels::XpSource;
use topcoat::router::error::SeeOther;
use twilight_http::response::DeserializeBodyError;
use zayden_core::RoleRefusal;

use crate::auth::AuthError;
use crate::form::FieldError;
use crate::guild::GuildError;

/// Why an engagement call failed.
///
/// Each message is the exact text the dashboard shows: render it through
/// [`server_error_text`](crate::util::server_error_text).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EngagementError {
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Guild(#[from] GuildError),
    #[error("{0}")]
    Server(String),
    #[error("invalid {0}")]
    Invalid(&'static str),
    #[error("that emoji is already mapped on that message")]
    EmojiAlreadyMapped,
    #[error("that channel is already on the list")]
    ChannelAlreadyListed,
    #[error(
        "Discord allows at most {0} channels per command. Remove one before \
         adding another."
    )]
    ChannelListFull(usize),
    #[error("that channel is not on this server's list")]
    ChannelNotListed,
    #[error("that image is not in this server's list")]
    ImageNotFound,
    #[error(
        "On the {tier} plan the {label} cooldown can't go below {floor}s. \
         {upgrade}"
    )]
    CooldownBelowFloor {
        tier: &'static str,
        label: &'static str,
        floor: i32,
        upgrade: String,
    },
    #[error("unknown field `{0}`")]
    UnknownField(String),
    #[error("duplicate field `{0}`")]
    DuplicateField(String),
    #[error("missing field `{0}`")]
    MissingField(&'static str),
    #[error("the form's guild is not the page's guild")]
    GuildMismatch,
    #[error("prompt text must be 1-500 characters")]
    PromptBody,
    #[error("a would-you-rather prompt needs two options separated by ` || `")]
    PromptWyr,
    #[error(
        "multiple-choice trivia needs 2-4 choices of 1-100 characters with the \
         answer among them; open-ended trivia needs 1-10 accepted answers of \
         1-100 characters"
    )]
    PromptTrivia,
    #[error("that prompt isn't in this deck")]
    PromptNotFound,
    #[error("{0} isn't in this server")]
    BotAbsent(&'static str),
    #[error("pick a text or announcement channel in this server")]
    QotdChannel,
    #[error("the QOTD hour must be a whole number from 0 to 23 (UTC)")]
    QotdHour,
    #[error(
        "this server already has 500 custom prompts for this bot; turn some off \
         or edit them instead"
    )]
    DeckFull,
    #[error("pick a text or announcement channel in this server")]
    TextChannel,
    #[error(
        "a server can have at most 10 pie channels; remove one before adding another"
    )]
    PieChannelsFull,
    #[error("free servers get 1 counting channel; Zayden Pro unlocks up to 5")]
    CountingChannelsFree,
    #[error(
        "a server can have at most 5 counting channels; remove one before adding another"
    )]
    CountingChannelsFull,
    #[error("the pie chance must be a whole number from 0 to 100")]
    PieRate,
    #[error("the chess hour must be a whole number from 0 to 23 (UTC)")]
    ChessHour,
    #[error("consecutive must be a whole number from 0 to 10")]
    CountingConsecutive,
    #[error("cooldown must be a whole number of seconds from 0 to 86400")]
    CountingCooldown,
    #[error("checkpoints must be every 0 to 1000000 counts")]
    CountingCheckpoint,
    #[error("{0} must be a whole number from -1000000000000 to 1000000000000")]
    CountingNumber(&'static str),
    #[error("step can't be 0")]
    CountingStep,
    #[error("that sequence can't be written in this channel's number system")]
    CountingModeUnrepresentable,
    #[error("that number isn't in this channel's sequence")]
    CountingNotInSequence,
    #[error("that number is too large to set for this sequence")]
    CountingTooLarge,
    #[error("that number can't be written in this channel's number system")]
    CountingValueUnrepresentable,
    #[error("fail role duration must be a whole number of minutes from 0 to 43200")]
    CountingFailRoleMinutes,
    #[error("you need the Manage Roles permission to set a fail role")]
    CountingNeedManageRoles,
    #[error(
        "pick a plain role for the fail role: not @everyone, not a bot or integration role, and without moderation or admin permissions"
    )]
    CountingUnsafeRole,
    #[error("that role is not on this server")]
    CountingUnknownRole,
    #[error("a channel can have at most 25 bypass roles")]
    CountingBypassFull,
    #[error("webhook reposts need Zayden Pro")]
    CountingWebhookPro,
    #[error("Zayden needs the Manage Webhooks permission in that channel")]
    CountingWebhookPermission,
    #[error("couldn't create a webhook in that channel; it may already have 15")]
    CountingWebhookFailed,
    #[error("the server save cap must be from 1 to 5")]
    CountingSavesCap,
    #[error("the goal must be a whole number of 1 or more, or empty to clear it")]
    CountingGoal,
    #[error("the goal must be ahead of the current count")]
    CountingGoalBehind,
    #[error("{0}")]
    CountingRule(String),
    #[error("the count must be a whole number from 1 to 1000000000")]
    CountingRuleN,
    #[error("{0}")]
    CountingFilter(String),
    #[error("a counting channel can have at most 10 filters")]
    CountingFiltersFull,
    #[error("that filter already exists")]
    CountingFilterExists,
    #[error("that filter no longer exists")]
    CountingFilterMissing,
    #[error("{0}")]
    CountingRulePattern(String),
    #[error("the count to set must be a whole number from 0 to 1000000")]
    CountingRuleTarget,
    #[error("Zayden needs the Manage Roles permission in that channel to unlock it")]
    CountingUnlockDenied,
    #[error(
        "free servers get 3 automations per channel; Zayden Pro raises that to 25"
    )]
    CountingRulesFree,
    #[error("a channel can have at most 25 automations")]
    CountingRulesFull,
    #[error("that automation no longer exists")]
    CountingRuleMissing,
    #[error("pick a role for that action")]
    CountingRuleNeedsRole,
    #[error("enter the message or emoji for that action")]
    CountingRuleNeedsText,
    #[error("timeout settings are out of range: fails 1 to 50, minutes 1 to 43200")]
    CountingTimeout,
    #[error("liveboards need Zayden Pro")]
    CountingLiveboardPro,
    #[error("Zayden can't post in that channel")]
    CountingLiveboardAccess,
    #[error(
        "that role is above Zayden's highest role or your own, so it can't be assigned"
    )]
    CountingRoleTooHigh,
    #[error("reveal time must be between 10 seconds and 1 week")]
    InvalidRevealSecs,
    #[error("You need the Manage Roles permission to set up roles.")]
    RoleNeedManageRoles,
    #[error(
        "This role has elevated permissions or belongs to an integration, so Zayden can't hand it out."
    )]
    RoleUnsafe,
    #[error("This role is above the bot's highest role.")]
    RoleAboveBot,
    #[error("This role is above your highest role.")]
    RoleAboveMember,
    #[error("That channel is already excluded.")]
    BlockedChannelListed,
    #[error("You can exclude at most 50 channels.")]
    BlockedChannelsFull,
    #[error("That channel isn't excluded.")]
    BlockedChannelMissing,
    #[error("{0}")]
    RoleRefused(RoleRefusal),
    #[error("pick what members have to reach")]
    RewardStat,
    #[error("the goal must be a whole number of 1 or more")]
    RewardThreshold,
    #[error("pick a board")]
    RewardBoard,
    #[error("that board can't be shown that way; pick another scope")]
    RewardShape,
    #[error("only counting boards can be limited to one channel")]
    RewardChannelBoard,
    #[error("places must be a whole number from 1 to 25")]
    RewardPlaces,
    #[error("pick a role, an announcement channel, or both")]
    RewardNothing,
    #[error(
        "nobody wins an all-time board, so pick a role and no announcement channel"
    )]
    RewardAllTime,
    #[error("rewards on counting boards need Zayden Pro")]
    RewardPro,
    #[error("that is already set up")]
    RewardExists,
    #[error("a server can have at most {0} of these; remove one first")]
    RewardFull(i64),
    #[error("that no longer exists")]
    RewardMissing,
    /// Carries the form field that named the channel.
    #[error("pick a text or announcement channel in this server")]
    RewardTextChannel(&'static str),
    #[error("a badge name needs 1 to {} characters", milestones::badges::MAX_NAME)]
    BadgeName,
    #[error("pick a colour for the badge")]
    BadgeColour,
    #[error("this server already has a badge with that name")]
    BadgeExists,
    #[error(
        "this server already has {} badges; remove one first",
        milestones::badges::MAX_BADGES
    )]
    BadgesFull,
    #[error("{} must be a whole number from 0 to 100", .0.label())]
    XpPercent(XpSource),
    /// Carries the form field that was wrong.
    #[error("enter a whole number of days from 0 to 365")]
    RewardDays(&'static str),
}

impl EngagementError {
    /// Whether the caller was refused, as opposed to the server failing to
    /// serve them.
    #[must_use]
    pub const fn is_denied(&self) -> bool {
        match self {
            Self::Auth(auth) => auth.is_denied(),
            Self::Guild(guild) => guild.is_denied(),
            Self::Server(_)
            | Self::Invalid(_)
            | Self::EmojiAlreadyMapped
            | Self::ChannelAlreadyListed
            | Self::ChannelListFull(_)
            | Self::ChannelNotListed
            | Self::ImageNotFound
            | Self::CooldownBelowFloor { .. }
            | Self::UnknownField(_)
            | Self::DuplicateField(_)
            | Self::MissingField(_)
            | Self::GuildMismatch
            | Self::PromptBody
            | Self::PromptWyr
            | Self::PromptTrivia
            | Self::PromptNotFound
            | Self::BotAbsent(_)
            | Self::QotdChannel
            | Self::QotdHour
            | Self::DeckFull
            | Self::TextChannel
            | Self::PieChannelsFull
            | Self::CountingChannelsFree
            | Self::CountingChannelsFull
            | Self::PieRate
            | Self::ChessHour
            | Self::CountingConsecutive
            | Self::CountingCooldown
            | Self::CountingCheckpoint
            | Self::CountingNumber(_)
            | Self::CountingStep
            | Self::CountingModeUnrepresentable
            | Self::CountingNotInSequence
            | Self::CountingTooLarge
            | Self::CountingValueUnrepresentable
            | Self::CountingFailRoleMinutes
            | Self::CountingNeedManageRoles
            | Self::CountingUnsafeRole
            | Self::CountingUnknownRole
            | Self::CountingBypassFull
            | Self::CountingWebhookPro
            | Self::CountingWebhookPermission
            | Self::CountingWebhookFailed
            | Self::CountingSavesCap
            | Self::CountingGoal
            | Self::CountingGoalBehind
            | Self::CountingRule(_)
            | Self::CountingRuleN
            | Self::CountingFilter(_)
            | Self::CountingFiltersFull
            | Self::CountingFilterExists
            | Self::CountingFilterMissing
            | Self::CountingRulePattern(_)
            | Self::CountingRuleTarget
            | Self::CountingUnlockDenied
            | Self::CountingRulesFree
            | Self::CountingRulesFull
            | Self::CountingRuleMissing
            | Self::CountingRuleNeedsRole
            | Self::CountingRuleNeedsText
            | Self::CountingTimeout
            | Self::CountingLiveboardPro
            | Self::CountingLiveboardAccess
            | Self::CountingRoleTooHigh
            | Self::InvalidRevealSecs
            | Self::RoleNeedManageRoles
            | Self::RoleUnsafe
            | Self::RoleAboveBot
            | Self::RoleAboveMember
            | Self::BlockedChannelListed
            | Self::BlockedChannelsFull
            | Self::BlockedChannelMissing
            | Self::RoleRefused(_)
            | Self::RewardStat
            | Self::RewardThreshold
            | Self::RewardBoard
            | Self::RewardShape
            | Self::RewardChannelBoard
            | Self::RewardPlaces
            | Self::RewardNothing
            | Self::RewardAllTime
            | Self::RewardPro
            | Self::RewardExists
            | Self::RewardFull(_)
            | Self::RewardMissing
            | Self::RewardTextChannel(_)
            | Self::BadgeName
            | Self::BadgeColour
            | Self::BadgeExists
            | Self::BadgesFull
            | Self::XpPercent(_)
            | Self::RewardDays(_) => false,
        }
    }

    /// Whether the submitted form did not have the shape the save expects: an
    /// unknown, repeated or missing field, or a `guild` field that is not the
    /// page's guild. Pages answer these with 422.
    #[must_use]
    pub const fn is_invalid_form(&self) -> bool {
        matches!(
            self,
            Self::UnknownField(_)
                | Self::DuplicateField(_)
                | Self::MissingField(_)
                | Self::GuildMismatch
        )
    }

    /// A 303 to the login page for an unauthenticated caller, so `?` sends a
    /// signed-out visitor there; any other error comes back for the page to
    /// render inline.
    pub fn redirect_unauthenticated(self) -> Result<Self, SeeOther> {
        if let Self::Auth(auth) = self {
            return auth.redirect_unauthenticated().map(Self::Auth);
        }

        if let Self::Guild(guild) = self {
            return guild.redirect_unauthenticated().map(Self::Guild);
        }

        Ok(self)
    }
}

pub(crate) fn server_err(e: impl Display) -> EngagementError {
    EngagementError::Server(e.to_string())
}

impl From<FieldError> for EngagementError {
    fn from(e: FieldError) -> Self {
        match e {
            FieldError::Unknown(name) => Self::UnknownField(name),
            FieldError::Duplicate(name) => Self::DuplicateField(name),
            FieldError::Missing(name) => Self::MissingField(name),
        }
    }
}

impl From<sqlx::Error> for EngagementError {
    fn from(e: sqlx::Error) -> Self {
        server_err(e)
    }
}

impl From<twilight_http::Error> for EngagementError {
    fn from(e: twilight_http::Error) -> Self {
        server_err(e)
    }
}

impl From<DeserializeBodyError> for EngagementError {
    fn from(e: DeserializeBodyError) -> Self {
        server_err(e)
    }
}

impl From<greetings::GreetingsError> for EngagementError {
    fn from(e: greetings::GreetingsError) -> Self {
        server_err(e)
    }
}

impl From<reaction_roles::ReactionRoleError> for EngagementError {
    fn from(e: reaction_roles::ReactionRoleError) -> Self {
        server_err(e)
    }
}

impl From<levels::LevelsError> for EngagementError {
    fn from(e: levels::LevelsError) -> Self {
        match e {
            levels::LevelsError::BlockedChannelsFull => Self::BlockedChannelsFull,
            other @ (levels::LevelsError::Discord(_)
            | levels::LevelsError::Database(_)) => server_err(other),
        }
    }
}
