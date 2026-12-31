use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::page;
use topcoat::view::{View, ViewExt, attributes, component, view};
use zayden_app::mod_log::Source;

use super::fields::log_channels;
use super::state::{Done, PageState, settle};
use super::{Lists, Page, ensure_path_guild, settings_page};
use crate::app::guild::guild_id::guild_id;
use crate::auth::LogProblem;
use crate::components::alert::{AlertVariant, alert, alert_title};
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::field_row::{form_summary, select_row, toggle_row};
use crate::components::flash::flash;
use crate::components::save_bar::save_bar;
use crate::guild::dto::LogsSection;
use crate::guild::logs::{
    LogsSettingsForm,
    choice_value,
    save_logs_settings,
    send_test_entries,
};
use crate::guild::{GuildError, GuildForm};

const PAGE: Page = Page::Logs;
const FORM: &str = "logs-settings";
const TEST: &str = "logs-test";

#[derive(Clone, Copy)]
struct Row {
    name: &'static str,
    source: Source,
    empty: &'static str,
    may_be_off: bool,
    help: &'static str,
}

const ROWS: [Row; 10] = [
    Row {
        name: "all",
        source: Source::All,
        empty: "Off",
        may_be_off: false,
        help: "Every log below without a channel of its own goes here. Only moderators should see it.",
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
                            "Zayden can't see what staff do in Discord, so the server and members logs stay empty. It needs the View Audit Log permission."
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
                <legend>"Other bots"</legend>
                toggle_row(
                    form: FORM,
                    name: "skip_bots",
                    label: "Actions by other bots",
                    value: sent.flag("skip_bots", settings.skip_bots),
                    on_label: "Leave out",
                    off_label: "Log",
                    help: Some(
                        "For the server and members logs. Leave them out if your other bots keep a log of their own.",
                    ),
                    error: sent.error("skip_bots")
                )
            </fieldset>
            save_bar(notice: state.notice_for(FORM))
        </form>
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
