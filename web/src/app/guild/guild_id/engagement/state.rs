use topcoat::Result;
use topcoat::context::{Cx, try_context};
use topcoat::router::error::{rewrite, see_other};
use topcoat::router::request::headers;
use topcoat::router::{Body, Method, StatusCode, header};

use crate::engagement::EngagementError;
use crate::flash::{Flash, FlashKind, set_in, take};
use crate::util::server_error_text;

#[derive(Debug, Default)]
pub(super) struct PageState {
    notice: Option<Flash>,
    failure: Option<Failure>,
}

impl PageState {
    pub(super) fn load(cx: &Cx) -> Self {
        try_context::<Failure>(cx).map_or_else(
            || Self { notice: take(cx), failure: None },
            |failure| Self::failed(failure.clone()),
        )
    }

    pub(super) const fn failed(failure: Failure) -> Self {
        Self { notice: None, failure: Some(failure) }
    }

    pub(super) const fn status(&self) -> StatusCode {
        if self.failure.is_some() {
            StatusCode::UNPROCESSABLE_ENTITY
        } else {
            StatusCode::OK
        }
    }

    pub(super) fn top_notice(&self) -> Option<&Flash> {
        self.notice.as_ref().filter(|notice| notice.section.is_none())
    }

    pub(super) fn notice_for(&self, section: &str) -> Option<&Flash> {
        self.notice.as_ref().filter(|notice| notice.is_for(section))
    }

    pub(super) fn sent(&self, form: &str) -> Sent<'_> {
        Sent(self.failure.as_ref().filter(|failure| failure.form == form))
    }

    pub(super) fn sent_for_channel(&self, form: &str, channel_id: i64) -> Sent<'_> {
        Sent(self.failure.as_ref().filter(|failure| {
            failure.form == form && failure.channel_id() == Some(channel_id)
        }))
    }

    pub(super) fn failed_outside(&self, forms: &[&str], known: &[i64]) -> bool {
        self.failure.as_ref().is_some_and(|failure| {
            forms.contains(&failure.form)
                && failure.channel_id().is_none_or(|id| !known.contains(&id))
        })
    }

    pub(super) fn any_failure(&self) -> Option<&str> {
        self.failure.as_ref().map(|failure| failure.message.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Failure {
    form: &'static str,
    values: Vec<(String, String)>,
    message: String,
    field: Option<String>,
}

impl Failure {
    pub(super) fn new(
        form: &'static str,
        values: Vec<(String, String)>,
        error: &EngagementError,
    ) -> Self {
        let message = if error.is_denied() {
            DENIED.to_owned()
        } else {
            plain(&error.to_string()).to_owned()
        };
        Self { form, values, message, field: field_of(error).map(str::to_owned) }
    }

    fn channel_id(&self) -> Option<i64> {
        self.values
            .iter()
            .find(|(key, _)| key == "channel_id")
            .and_then(|(_, value)| value.trim().parse().ok())
    }
}

const DENIED: &str = "you need Manage Server in this server to change this";

fn field_of(error: &EngagementError) -> Option<&str> {
    match error {
        EngagementError::UnknownField(name)
        | EngagementError::DuplicateField(name) => Some(name.as_str()),
        EngagementError::MissingField(name)
        | EngagementError::CountingNumber(name)
        | EngagementError::RewardTextChannel(name)
        | EngagementError::RewardDays(name) => Some(*name),
        EngagementError::XpPercent(source) => Some(source.key()),
        EngagementError::Invalid("channel id")
        | EngagementError::ChannelAlreadyListed
        | EngagementError::ChannelListFull(_)
        | EngagementError::ChannelNotListed
        | EngagementError::QotdChannel
        | EngagementError::TextChannel
        | EngagementError::PieChannelsFull
        | EngagementError::CountingChannelsFree
        | EngagementError::CountingChannelsFull
        | EngagementError::BlockedChannelListed
        | EngagementError::BlockedChannelsFull
        | EngagementError::BlockedChannelMissing
        | EngagementError::RewardChannelBoard => Some("channel_id"),
        EngagementError::PieRate => Some("rate"),
        EngagementError::CountingConsecutive => Some("consecutive"),
        EngagementError::CountingCooldown => Some("cooldown"),
        EngagementError::CountingCheckpoint => Some("checkpoint"),
        EngagementError::CountingStep => Some("step"),
        EngagementError::CountingModeUnrepresentable => Some("sequence"),
        EngagementError::CountingNotInSequence
        | EngagementError::CountingTooLarge
        | EngagementError::CountingValueUnrepresentable => Some("value"),
        EngagementError::CountingFailRoleMinutes => Some("minutes"),
        EngagementError::CountingNeedManageRoles
        | EngagementError::CountingUnsafeRole
        | EngagementError::CountingUnknownRole
        | EngagementError::CountingBypassFull
        | EngagementError::CountingRuleNeedsRole
        | EngagementError::CountingRoleTooHigh
        | EngagementError::RoleNeedManageRoles
        | EngagementError::RoleUnsafe
        | EngagementError::RoleAboveBot
        | EngagementError::RoleAboveMember
        | EngagementError::RoleRefused(_)
        | EngagementError::RewardNothing => Some("role_id"),
        EngagementError::RewardStat => Some("stat"),
        EngagementError::RewardThreshold => Some("threshold"),
        EngagementError::RewardBoard | EngagementError::RewardPro => Some("board"),
        EngagementError::RewardShape => Some("scope"),
        EngagementError::RewardPlaces => Some("places"),
        EngagementError::BadgeName | EngagementError::BadgeExists => Some("name"),
        EngagementError::BadgeColour => Some("colour"),
        EngagementError::RewardAllTime => Some("announce_channel_id"),
        EngagementError::CountingWebhookPro
        | EngagementError::CountingWebhookPermission
        | EngagementError::CountingWebhookFailed => Some("enabled"),
        EngagementError::CountingSavesCap => Some("cap"),
        EngagementError::CountingGoal | EngagementError::CountingGoalBehind => {
            Some("goal")
        },
        EngagementError::CountingRule(_)
        | EngagementError::CountingRuleNeedsText => Some("content"),
        EngagementError::CountingRuleN => Some("n"),
        EngagementError::CountingFilter(_)
        | EngagementError::CountingFiltersFull
        | EngagementError::CountingFilterExists
        | EngagementError::CountingRulePattern(_) => Some("pattern"),
        EngagementError::CountingRuleTarget => Some("target"),
        EngagementError::CountingRulesFree | EngagementError::CountingRulesFull => {
            Some("trigger")
        },
        EngagementError::CountingTimeout => Some("fails"),
        EngagementError::CountingLiveboardPro
        | EngagementError::CountingLiveboardAccess => Some("target_channel_id"),
        EngagementError::EmojiAlreadyMapped => Some("emoji"),
        EngagementError::CooldownBelowFloor { label, .. } => {
            Some(if *label == "per-member" {
                "user_cooldown"
            } else {
                "guild_cooldown"
            })
        },
        EngagementError::PromptBody | EngagementError::PromptWyr => Some("body"),
        EngagementError::PromptTrivia => Some("choice_1"),
        EngagementError::InvalidRevealSecs => Some("reveal_secs"),
        EngagementError::QotdHour | EngagementError::ChessHour => Some("hour"),
        EngagementError::Invalid(_)
        | EngagementError::PromptNotFound
        | EngagementError::DeckFull
        | EngagementError::BotAbsent(_)
        | EngagementError::Auth(_)
        | EngagementError::Guild(_)
        | EngagementError::Server(_)
        | EngagementError::ImageNotFound
        | EngagementError::CountingRuleMissing
        | EngagementError::RewardExists
        | EngagementError::RewardFull(_)
        | EngagementError::RewardMissing
        | EngagementError::BadgesFull
        | EngagementError::CountingFilterMissing
        | EngagementError::CountingUnlockDenied
        | EngagementError::GuildMismatch => None,
    }
}

pub(super) fn plain(message: &str) -> &str {
    let prefix = server_error_text("");
    message.strip_prefix(prefix.as_str()).unwrap_or(message)
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Sent<'a>(Option<&'a Failure>);

impl<'a> Sent<'a> {
    fn submitted(self, name: &str) -> Option<&'a str> {
        self.0?
            .values
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub(super) fn value<'b>(self, name: &str, stored: &'b str) -> &'b str
    where
        'a: 'b,
    {
        self.submitted(name).unwrap_or(stored)
    }

    pub(super) fn error(self, name: &str) -> Option<&'a str> {
        let failure = self.0?;
        (failure.field.as_deref() == Some(name)).then_some(failure.message.as_str())
    }

    pub(super) fn summary(self) -> Option<&'a str> {
        self.0.map(|failure| failure.message.as_str())
    }
}

pub(super) fn rerender(cx: &Cx, page: &str, failure: Failure) -> topcoat::Error {
    let mut sent = headers(cx).clone();
    sent.remove(header::CONTENT_TYPE);
    sent.remove(header::CONTENT_LENGTH);

    rewrite(page, Body::empty())
        .method(Method::GET)
        .headers(sent)
        .with(failure)
        .into()
}

pub(super) struct Done<'a> {
    pub(super) page: String,
    pub(super) section: Option<&'a str>,
    pub(super) message: &'a str,
}

pub(super) fn settle(
    cx: &Cx,
    form: &'static str,
    values: Vec<(String, String)>,
    result: std::result::Result<(), EngagementError>,
    done: &Done<'_>,
) -> Result<Failure> {
    let error = match result {
        Ok(()) => {
            if let Some(section) = done.section {
                set_in(cx, FlashKind::Success, done.message, section)?;
            } else {
                crate::flash::set(cx, FlashKind::Success, done.message)?;
            }
            let location = done.section.map_or_else(
                || done.page.clone(),
                |section| format!("{}#{section}", done.page),
            );
            return Err(see_other(location).into());
        },
        Err(error) => error.redirect_unauthenticated()?,
    };

    Ok(Failure::new(form, values, &error))
}
