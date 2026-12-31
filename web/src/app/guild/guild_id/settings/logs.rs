use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::page;
use topcoat::runtime::{link_attrs, prefetch_mode};
use topcoat::view::{Child, View, ViewExt, attributes, component, view};
use twilight_model::channel::ChannelType;
use zayden_app::config::LoggingSettingsRow;
use zayden_app::mod_log::Source;

use super::fields::{channels, log_channels, roles};
use super::state::{Done, PageState, settle};
use super::{Lists, Page, ensure_path_guild, settings_page};
use crate::app::guild::guild_id::guild_id;
use crate::auth::LogProblem;
use crate::components::alert::{AlertVariant, alert, alert_title};
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::confirm_dialog::confirm_dialog;
use crate::components::data_table::{data_cell, data_row, data_table};
use crate::components::field_row::{
    Range,
    form_summary,
    select_row,
    text_row,
    toggle_row,
};
use crate::components::flash::flash;
use crate::components::pickers::SelectOption;
use crate::components::plan_note::PLANS_PATH;
use crate::components::save_bar::save_bar;
use crate::guild::dto::{IgnoredRow, LogsSection};
use crate::guild::logs::{
    Ignored,
    IgnoredForm,
    LogsSettingsForm,
    choice_value,
    ignore,
    save_logs_settings,
    send_test_entries,
    stop_ignoring,
};
use crate::guild::{GuildError, GuildForm};

const PAGE: Page = Page::Logs;
const FORM: &str = "logs-settings";
const TEST: &str = "logs-test";
const IGNORED_SECTION: &str = "logs-ignored";
const STOP_IGNORING: &str = "stop-ignoring";
const IGNORABLE: &[ChannelType] = &[
    ChannelType::GuildText,
    ChannelType::GuildAnnouncement,
    ChannelType::GuildForum,
    ChannelType::GuildMedia,
    ChannelType::GuildVoice,
    ChannelType::GuildStageVoice,
    ChannelType::GuildCategory,
];

#[derive(Clone, Copy)]
struct Row {
    name: &'static str,
    source: Source,
    empty: &'static str,
    may_be_off: bool,
    help: &'static str,
}

const ROWS: [Row; 13] = [
    Row {
        name: "all",
        source: Source::All,
        empty: "Off",
        may_be_off: false,
        help: "Every log below without a channel of its own goes here, except joins, voice and messages. Only moderators should see it.",
    },
    Row {
        name: "infractions",
        source: Source::Infractions,
        empty: "Same as the main log",
        may_be_off: true,
        help: "Warnings, mutes and bans from /moderator infraction, and features taken away with /moderator restrict.",
    },
    Row {
        name: "honeypot",
        source: Source::Honeypot,
        empty: "Same as the main log",
        may_be_off: true,
        help: "Everyone the honeypot bans, and whether they can rejoin.",
    },
    Row {
        name: "role_grants",
        source: Source::RoleGrants,
        empty: "Same as the main log",
        may_be_off: true,
        help: "Roles that Zayden gives or takes away by a rule, and roles it wasn't allowed to change.",
    },
    Row {
        name: "tickets",
        source: Source::Tickets,
        empty: "Same as the main log",
        may_be_off: true,
        help: "Tickets that are solved, closed, or closed for being idle.",
    },
    Row {
        name: "settings",
        source: Source::Settings,
        empty: "Same as the main log",
        may_be_off: true,
        help: "Who changed which setting, and modules switched on or off. Not covered yet: counting, games, levels, rewards, feeds, support roles and helper links, reaction roles, and greeting channels and images.",
    },
    Row {
        name: "server",
        source: Source::Server,
        empty: "Same as the main log",
        may_be_off: true,
        help: "Changes to channels, roles, permissions, invites, webhooks, emoji, apps, AutoMod rules and the server's own settings, and who made them.",
    },
    Row {
        name: "members",
        source: Source::Members,
        empty: "Same as the main log",
        may_be_off: true,
        help: "Kicks, bans, timeouts, nicknames and roles that staff or other bots change in Discord. What Zayden does itself is in the logs above.",
    },
    Row {
        name: "joins",
        source: Source::Joins,
        empty: "Off",
        may_be_off: false,
        help: "Everyone who joins, with the age of their account, and everyone who leaves. A kick or a ban shows up here as leaving too. Not part of the main log, because it can be busy.",
    },
    Row {
        name: "voice",
        source: Source::Voice,
        empty: "Off",
        may_be_off: false,
        help: "Who joins, leaves and switches voice channels, and when staff move or disconnect someone. Not part of the main log, because it can be busy.",
    },
    Row {
        name: "messages",
        source: Source::Messages,
        empty: "Off",
        may_be_off: false,
        help: "What members delete or edit, and what staff delete or pin. It also shows messages from private channels, so only people who may read those should see it. Not part of the main log.",
    },
    Row {
        name: "marketplace",
        source: Source::Marketplace,
        empty: "Same as the main log",
        may_be_off: true,
        help: "Posts, edits, trades and flagged replies.",
    },
    Row {
        name: "marketplace_reports",
        source: Source::MarketplaceReports,
        empty: "Same as the marketplace log",
        may_be_off: false,
        help: "Without a channel, members can't report a post.",
    },
];

#[page(with(Metadata::new().title("Logs - Zayden Dashboard")))]
async fn logs(cx: &Cx) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let state = PageState::load(cx);

    Ok(view! { settings_page(guild_id: guild_id, page: PAGE, state: &state) })
}

#[page(POST, with(Metadata::new().title("Logs - Zayden Dashboard")))]
async fn save(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let values = pairs.clone();
    let result = save_logs(cx, guild_id, pairs).await;
    let failure = settle(cx, FORM, values, result, &Done {
        page: PAGE.href(guild_id),
        section: Some(FORM),
        message: "Log settings saved.",
    })?;
    let state = PageState::failed(failure);

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

#[page(POST "./test", with(Metadata::new().title("Logs - Zayden Dashboard")))]
async fn send_test(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let values = pairs.clone();
    let result = test_logs(cx, guild_id, pairs).await;
    let failure = settle(cx, TEST, values, result, &Done {
        page: PAGE.href(guild_id),
        section: Some(TEST),
        message: "Test entries are on their way.",
    })?;
    let state = PageState::failed(failure);

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

#[page(POST "./ignore", with(Metadata::new().title("Logs - Zayden Dashboard")))]
async fn add_ignored(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let kind = pairs
        .iter()
        .find(|(key, _)| key == "kind")
        .and_then(|(_, value)| Ignored::parse(value).ok())
        .unwrap_or(Ignored::Channel);
    let values = pairs.clone();
    let result = async {
        let form = IgnoredForm::from_pairs(pairs)?;
        ensure_path_guild(&form.guild, guild_id)?;
        ignore(cx, &form).await
    }
    .await;
    let failure = settle(cx, add_form(kind), values, result, &Done {
        page: PAGE.href(guild_id),
        section: Some(IGNORED_SECTION),
        message: "Left out of the voice and messages logs.",
    })?;
    let state = PageState::failed(failure);

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

#[page(POST "./stop-ignoring", with(Metadata::new().title("Logs - Zayden Dashboard")))]
async fn remove_ignored(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let values = pairs.clone();
    let result = async {
        let form = IgnoredForm::from_pairs(pairs)?;
        ensure_path_guild(&form.guild, guild_id)?;
        stop_ignoring(cx, &form).await
    }
    .await;
    let failure = settle(cx, STOP_IGNORING, values, result, &Done {
        page: PAGE.href(guild_id),
        section: Some(IGNORED_SECTION),
        message: "Logged again.",
    })?;
    let state = PageState::failed(failure);

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

const fn add_form(kind: Ignored) -> &'static str {
    match kind {
        Ignored::Channel => "ignore-channel",
        Ignored::Role => "ignore-role",
        Ignored::Member => "ignore-member",
    }
}

async fn save_logs(
    cx: &Cx,
    guild_id: &str,
    pairs: Vec<(String, String)>,
) -> std::result::Result<(), GuildError> {
    let form = LogsSettingsForm::from_pairs(pairs)?;
    ensure_path_guild(&form.guild, guild_id)?;
    save_logs_settings(cx, &form).await
}

async fn test_logs(
    cx: &Cx,
    guild_id: &str,
    pairs: Vec<(String, String)>,
) -> std::result::Result<(), GuildError> {
    let form = GuildForm::from_pairs(pairs)?;
    ensure_path_guild(&form.guild, guild_id)?;
    send_test_entries(cx, &form).await
}

const fn problem_text(problem: LogProblem) -> &'static str {
    match problem {
        LogProblem::Missing => {
            "This channel was deleted, so nothing is logged there."
        },
        LogProblem::WrongKind => "Zayden can't log in this kind of channel.",
        LogProblem::CannotPost => {
            "Zayden can't post there. It needs View Channel, Send Messages and Embed \
             Links."
        },
        LogProblem::Public => "Everyone in the server can read this log.",
    }
}

fn warning(lists: &Lists, channel: i64, problem: LogProblem) -> String {
    let id = channel.to_string();
    let name = lists
        .channels()
        .ok()
        .and_then(|channels| channels.iter().find(|known| known.id == id))
        .map_or_else(|| id.clone(), |known| format!("#{}", known.name));
    format!("{name}: {}", problem_text(problem))
}

#[component]
pub(super) async fn tab(
    cx: &Cx,
    guild_id: &str,
    settings: &LogsSection,
    lists: &Lists,
    state: &PageState,
) -> Result<impl View> {
    let sent = state.sent(FORM);
    let tested = state.sent(TEST);
    let test_action = format!("{}/test", PAGE.href(guild_id));
    let days =
        Range { min: 0, max: Some(LoggingSettingsRow::MAX_YOUNG_ACCOUNT_DAYS) };

    Ok(view! {
        <form
            id=(FORM)
            method="post"
            action=(PAGE.href(guild_id))
            data-pending=""
            data-dirty-guard=""
        >
            if let Some(message) = sent.summary() {
                form_summary(form: FORM, message: message)
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <fieldset class="settings-section">
                <legend>"Channels"</legend>
                <p class="page-lead">
                    "When someone changes a channel here, Zayden says so in the old channel and in the new one."
                </p>
                #[key(index)]
                for (index, (channel, problem)) in settings.problems.iter().enumerate() {
                    alert(
                        variant: AlertVariant::Neutral,
                        attrs: attributes! { class="warning" },
                        alert_title((warning(lists, *channel, *problem)))
                    )
                }
                if settings.audit_log_hidden {
                    alert(
                        variant: AlertVariant::Neutral,
                        attrs: attributes! { class="warning" },
                        alert_title(
                            "Zayden can't see what staff do in Discord. The server and members logs stay empty, the voice log misses staff who move or disconnect someone, and the messages log doesn't say when staff delete or pin something. It needs the View Audit Log permission."
                        )
                    )
                }
                #[key(row.name)]
                for row in ROWS {
                    let stored = choice_value(settings.choices.choice(row.source));
                    select_row(
                        form: FORM,
                        name: row.name,
                        label: row.source.label(),
                        selected: sent.value(row.name, Some(&stored)),
                        options: log_channels(lists, row.may_be_off),
                        help: Some(row.help),
                        error: sent.error(row.name),
                        empty: row.empty
                    )
                }
            </fieldset>
            <fieldset class="settings-section">
                <legend>"Message text"</legend>
                <p class="page-lead">
                    "To show what was deleted or edited, Zayden keeps the text of each message for 24 hours, encrypted. In servers with Pro it keeps it for 7 days, and with Ultra for 30. A longer time only counts for messages sent or edited from then on. "
                    <a (link_attrs(cx, PLANS_PATH, prefetch_mode(cx)))>"See plans"</a>
                </p>
            </fieldset>
            <fieldset class="settings-section">
                <legend>"New accounts"</legend>
                text_row(
                    form: FORM,
                    name: "young_account_days",
                    label: "Mark accounts younger than (days)",
                    value: sent.value(
                        "young_account_days",
                        Some(&settings.young_account_days),
                    ),
                    help: Some(
                        "In the joins log, so a raid of new accounts stands out. 0 marks none.",
                    ),
                    error: sent.error("young_account_days"),
                    range: Some(days)
                )
            </fieldset>
            <fieldset class="settings-section">
                <legend>"Other bots"</legend>
                toggle_row(
                    form: FORM,
                    name: "skip_bots",
                    label: "Actions by other bots",
                    value: sent.flag("skip_bots", settings.skip_bots),
                    on_label: "Leave out",
                    off_label: "Log",
                    help: Some(
                        "For the server, members, joins, voice and messages logs. Leave them out if your other bots keep a log of their own. Their replies to slash commands are never logged.",
                    ),
                    error: sent.error("skip_bots")
                )
            </fieldset>
            save_bar(notice: state.notice_for(FORM))
        </form>
        ignored(
            guild_id: guild_id,
            entries: &settings.ignored,
            lists: lists,
            state: state
        )
        <form id=(TEST) method="post" action=(test_action.as_str()) data-pending="">
            if let Some(message) = tested.summary() {
                form_summary(form: TEST, message: message, outcome: "Not sent")
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <fieldset class="settings-section">
                <legend>"Test"</legend>
                <p class="field-hint">
                    "Goes to every channel in use, and shows up within a minute or two. Save your changes first."
                </p>
                flash(notice: state.notice_for(TEST))
                <div class="form-actions">
                    <button
                        type="submit"
                        class=(button_variants(ButtonVariant::Secondary, ButtonSize::Md))
                        data-pending-label="Sending\u{2026}"
                    >
                        "Send a test entry"
                    </button>
                </div>
            </fieldset>
        </form>
    }
    .boxed())
}

struct LeftOut {
    key: String,
    kind: Ignored,
    id: String,
    name: String,
    label: &'static str,
}

impl LeftOut {
    fn new(lists: &Lists, row: &IgnoredRow) -> Self {
        let unknown = || format!("unknown ({})", row.id);
        let (name, label) = match row.kind {
            Ignored::Channel => lists
                .channels()
                .ok()
                .and_then(|channels| {
                    channels.iter().find(|known| known.id == row.id)
                })
                .map_or_else(
                    || (unknown(), "Channel"),
                    |known| {
                        if known.kind == ChannelType::GuildCategory {
                            (format!("{} (category)", known.name), "Category")
                        } else {
                            (format!("#{}", known.name), "Channel")
                        }
                    },
                ),
            Ignored::Role => (
                lists
                    .roles()
                    .ok()
                    .and_then(|roles| roles.iter().find(|role| role.id == row.id))
                    .map_or_else(unknown, |role| format!("@{}", role.name)),
                "Role",
            ),
            Ignored::Member => (row.name.clone().unwrap_or_else(unknown), "Member"),
        };

        Self {
            key: format!("{}-{}", row.kind.as_str(), row.id),
            kind: row.kind,
            id: row.id.clone(),
            name,
            label,
        }
    }
}

fn not_left_out(
    options: std::result::Result<Vec<SelectOption>, &'static str>,
    entries: &[IgnoredRow],
    kind: Ignored,
) -> std::result::Result<Vec<SelectOption>, &'static str> {
    options.map(|mut options| {
        options.retain(|option| {
            !entries.iter().any(|row| row.kind == kind && row.id == option.value)
        });
        options
    })
}

#[component]
async fn ignore_form(
    cx: &Cx,
    guild_id: &str,
    kind: Ignored,
    entries: &[IgnoredRow],
    state: &PageState,
    #[default] child: Child<'_>,
) -> Result<impl View> {
    let form = add_form(kind);
    let added = state.sent(form);
    let action = format!("{}/ignore", PAGE.href(guild_id));
    let full = entries.iter().filter(|row| row.kind == kind).count()
        >= LoggingSettingsRow::MAX_IGNORED;
    let button = match kind {
        Ignored::Channel => "Leave out channel",
        Ignored::Role => "Leave out role",
        Ignored::Member => "Leave out member",
    };

    Ok(view! {
        if full {
            <p class="page-lead">
                (format!(
                    "All {} {} slots are in use. Remove one to add another.",
                    LoggingSettingsRow::MAX_IGNORED,
                    kind.as_str(),
                ))
            </p>
        } else {
            <form id=(form) method="post" action=(action.as_str()) data-pending="">
                if let Some(message) = added.summary() {
                    form_summary(form: form, message: message, outcome: "Not added")
                }
                <input type="hidden" name="guild" value=(guild_id)>
                <input type="hidden" name="kind" value=(kind.as_str())>
                (child)
                <div class="form-actions">
                    <button
                        type="submit"
                        class=(button_variants(ButtonVariant::Secondary, ButtonSize::Md))
                        data-pending-label="Adding\u{2026}"
                    >
                        (button)
                    </button>
                </div>
            </form>
        }
    })
}

#[component]
async fn ignored(
    cx: &Cx,
    guild_id: &str,
    entries: &[IgnoredRow],
    lists: &Lists,
    state: &PageState,
) -> Result<impl View> {
    let rows: Vec<LeftOut> =
        entries.iter().map(|row| LeftOut::new(lists, row)).collect();
    let channel_choices =
        not_left_out(channels(lists, IGNORABLE), entries, Ignored::Channel);
    let role_choices = not_left_out(roles(lists), entries, Ignored::Role);
    let channel = state.sent(add_form(Ignored::Channel));
    let role = state.sent(add_form(Ignored::Role));
    let member = state.sent(add_form(Ignored::Member));
    let removed = state.sent(STOP_IGNORING);
    let remove_action = format!("{}/{STOP_IGNORING}", PAGE.href(guild_id));

    Ok(view! {
        <section
            class="settings-section"
            id=(IGNORED_SECTION)
            aria-labelledby="logs-ignored-title"
        >
            <h2 class="label" id="logs-ignored-title">
                "Left out of the voice and messages logs"
            </h2>
            <p class="page-lead">
                "The voice and messages logs skip these channels, roles and members. A category skips all of its channels, and a channel all of its threads. In the messages log, a role only counts for what is sent or edited after you add it. When anyone else switches between a skipped channel and one that isn't skipped, that is still logged. So is what staff do: moving or disconnecting someone, and deleting or pinning messages. If Zayden doesn't have the text of a deleted message, it can't tell who wrote it, so that is logged too. Texts it kept earlier are deleted with their message or when their time is up."
            </p>
            flash(notice: state.notice_for(IGNORED_SECTION))
            ignore_form(
                guild_id: guild_id,
                kind: Ignored::Channel,
                entries: entries,
                state: state,
                select_row(
                    form: add_form(Ignored::Channel),
                    name: "id",
                    label: "Leave out a channel or category",
                    selected: channel.value("id", None),
                    options: channel_choices,
                    error: channel.error("id")
                )
            )
            ignore_form(
                guild_id: guild_id,
                kind: Ignored::Role,
                entries: entries,
                state: state,
                select_row(
                    form: add_form(Ignored::Role),
                    name: "id",
                    label: "Leave out a role",
                    selected: role.value("id", None),
                    options: role_choices,
                    error: role.error("id")
                )
            )
            ignore_form(
                guild_id: guild_id,
                kind: Ignored::Member,
                entries: entries,
                state: state,
                text_row(
                    form: add_form(Ignored::Member),
                    name: "id",
                    label: "Leave out a member",
                    value: member.value("id", None),
                    help: Some("The member's Discord user ID."),
                    error: member.error("id"),
                    numeric: true,
                    required: true
                )
            )
            if let Some(message) = removed.summary() {
                form_summary(
                    form: STOP_IGNORING,
                    message: message,
                    outcome: "Not removed"
                )
            }
            if rows.is_empty() {
                <p class="page-lead">"Nothing is left out."</p>
            } else {
                data_table(
                    caption: "Left out of the voice and messages logs",
                    columns: &["Name", "Kind", "Action"],
                    #[key(row.key.as_str())]
                    for row in &rows {
                        let confirm_title = format!("Log {} again?", row.name);
                        let trigger_label = format!("Remove {}", row.name);
                        data_row(
                            data_cell(label: "Name", header: true, (row.name.as_str()))
                            data_cell(label: "Kind", (row.label))
                            data_cell(
                                label: "Action",
                                <form
                                    method="post"
                                    action=(remove_action.as_str())
                                    data-pending=""
                                >
                                    <input type="hidden" name="guild" value=(guild_id)>
                                    <input type="hidden" name="kind" value=(row.kind.as_str())>
                                    <input type="hidden" name="id" value=(row.id.as_str())>
                                    confirm_dialog(
                                        trigger: "Remove",
                                        title: &confirm_title,
                                        confirm: "Log again",
                                        trigger_label: Some(&trigger_label)
                                    )
                                </form>
                            )
                        )
                    }
                )
            }
        </section>
    }
    .boxed())
}
