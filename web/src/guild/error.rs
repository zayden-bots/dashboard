use std::fmt::Display;

use topcoat::router::error::SeeOther;
use twilight_http::response::DeserializeBodyError;

use crate::auth::AuthError;
use crate::form::FieldError;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GuildError {
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error("{0}")]
    Server(String),
    #[error("unknown field `{0}`")]
    UnknownField(String),
    #[error("duplicate field `{0}`")]
    DuplicateField(String),
    #[error("missing field `{0}`")]
    MissingField(&'static str),
    #[error("invalid value for `{0}`")]
    InvalidField(&'static str),
    #[error("{saved} were saved, but {unsaved} were not: {reason}")]
    PartlySaved { saved: &'static str, unsaved: &'static str, reason: String },
    #[error("invalid wiki URL")]
    InvalidWikiUrl,
    #[error("the wiki URL must start with http:// or https://")]
    WikiUrlScheme,
    #[error("invalid role")]
    InvalidRole,
    #[error("{0}")]
    VerifiedRole(String),
    #[error("{0}")]
    TraderRole(String),
    #[error("that tag isn't in the forum you picked")]
    OtherForumTag(&'static str),
    #[error("{reason}")]
    LogChannel { field: &'static str, reason: &'static str },
    #[error("Pick a channel first.")]
    NoLogChannel,
    #[error("that role is already a support role")]
    DuplicateSupportRole,
    #[error("that role is already pinged")]
    DuplicatePingRole,
    #[error("at most {0} roles can be pinged")]
    TooManyPingRoles(usize),
    #[error("that role isn't pinged")]
    RoleNotPinged,
    #[error("choose an announcement channel first")]
    NoAnnounceChannel,
    #[error("that role can already make channels persistent")]
    DuplicatePersistentRole,
    #[error("at most {0} roles can make channels persistent")]
    TooManyPersistentRoles(usize),
    #[error("that role can't make channels persistent")]
    RoleNotPersistent,
    #[error("pick one, or enter a valid ID")]
    InvalidIgnoredId,
    #[error("that is already left out")]
    AlreadyIgnored,
    #[error("at most {0} of each kind can be left out")]
    TooManyIgnored(usize),
    #[error("that isn't left out")]
    NotIgnored,
    #[error("the message can be at most {0} characters")]
    MessageTooLong(usize),
    #[error("invalid user id")]
    InvalidUserId,
    #[error("invalid link: {0}")]
    InvalidLink(String),
    #[error("link must be an http:// or https:// address")]
    LinkScheme,
    #[error("link must not embed credentials")]
    LinkCredentials,
    #[error("link is too long")]
    LinkTooLong,
    #[error("select a category first")]
    NoCategory,
    #[error("enter a whole number of at least 1")]
    MaxPartners,
    #[error("invalid channel id")]
    InvalidChannelId,
    #[error("invalid email")]
    InvalidEmail,
    #[error("This Ko-fi email is already linked to an account.")]
    KofiEmailTaken,
    #[error("invalid application id")]
    InvalidApplicationId,
    #[error("unknown module")]
    UnknownModule,
    #[error("module {0} has no settings switch")]
    NoSettingsSwitch(String),
    #[error("{0} is switched on from its own settings page, not from this toggle.")]
    DerivedModule(&'static str),
    #[error("{bot} doesn't offer {module}.")]
    ModuleNotOffered { module: &'static str, bot: String },
    #[error("/{0} isn't registered for this server yet")]
    CommandNotRegistered(String),
    #[error(
        "Discord only lets a member with Manage Server change command \
         permissions, so /{0} can't be changed through operator access."
    )]
    OperatorCommandPermissions(String),
    #[error("Discord rejected the permission update for /{name}: {reason}")]
    PermissionUpdateRejected { name: String, reason: String },
    #[error(
        "Discord didn't accept the dashboard's sign-in for {bot}; turn \
         Greetings off from the overview instead."
    )]
    PermissionsNotAccepted { bot: String },
}

impl GuildError {
    #[must_use]
    pub const fn is_denied(&self) -> bool {
        matches!(self, Self::Auth(auth) if auth.is_denied())
    }

    #[must_use]
    pub const fn is_invalid_form(&self) -> bool {
        matches!(
            self,
            Self::UnknownField(_)
                | Self::DuplicateField(_)
                | Self::MissingField(_)
                | Self::InvalidField(_)
        )
    }

    pub fn redirect_unauthenticated(self) -> Result<Self, SeeOther> {
        let Self::Auth(auth) = self else {
            return Ok(self);
        };
        auth.redirect_unauthenticated().map(Self::Auth)
    }
}

pub(crate) fn server_err(e: impl Display) -> GuildError {
    GuildError::Server(e.to_string())
}

impl From<FieldError> for GuildError {
    fn from(e: FieldError) -> Self {
        match e {
            FieldError::Unknown(name) => Self::UnknownField(name),
            FieldError::Duplicate(name) => Self::DuplicateField(name),
            FieldError::Missing(name) => Self::MissingField(name),
        }
    }
}

impl From<sqlx::Error> for GuildError {
    fn from(e: sqlx::Error) -> Self {
        server_err(e)
    }
}

impl From<twilight_http::Error> for GuildError {
    fn from(e: twilight_http::Error) -> Self {
        server_err(e)
    }
}

impl From<DeserializeBodyError> for GuildError {
    fn from(e: DeserializeBodyError) -> Self {
        server_err(e)
    }
}
