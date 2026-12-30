use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::page;
use topcoat::view::{View, ViewExt, component, view};
use twilight_model::channel::ChannelType;
use zayden_app::config::MarketSettingsRow;

use super::fields::{channels, forum_tags, log_channels, roles};
use super::header::switch_module;
use super::state::{Done, PageState, settle};
use super::{Lists, Page, ROLE_ORDER_NOTE, ensure_path_guild, settings_page};
use crate::app::guild::guild_id::guild_id;
use crate::components::field_row::{
    Range,
    form_summary,
    select_row,
    text_row,
    toggle_row,
};
use crate::components::save_bar::save_bar;
use crate::guild::GuildError;
use crate::guild::dto::MarketplaceSection;
use crate::guild::settings::{
    MARKET_TAGS,
    read_marketplace_form,
    save_marketplace_settings,
};

const PAGE: Page = Page::Marketplace;
const FORM: &str = "marketplace-settings";

#[page(with(Metadata::new().title("Marketplace - Zayden Dashboard")))]
async fn marketplace(cx: &Cx) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let state = PageState::load(cx);

    Ok(view! { settings_page(guild_id: guild_id, page: PAGE, state: &state) })
}

#[page(POST, with(Metadata::new().title("Marketplace - Zayden Dashboard")))]
async fn save(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let values = pairs.clone();
    let result = save_marketplace(cx, guild_id, pairs).await;
    let failure = settle(cx, FORM, values, result, &Done {
        page: PAGE.href(guild_id),
        section: Some(FORM),
        message: "Marketplace settings saved.",
    })?;
    let state = PageState::failed(failure);

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

#[page(POST "./module", with(Metadata::new().title("Marketplace - Zayden Dashboard")))]
async fn switch(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let state = PageState::failed(switch_module(cx, guild_id, PAGE, pairs).await?);

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

async fn save_marketplace(
    cx: &Cx,
    guild_id: &str,
    pairs: Vec<(String, String)>,
) -> std::result::Result<(), GuildError> {
    let (form, tags) = read_marketplace_form(pairs)?;
    ensure_path_guild(&form.guild, guild_id)?;
    save_marketplace_settings(cx, &form, &tags).await
}

#[component]
pub(super) async fn tab(
    cx: &Cx,
    guild_id: &str,
    settings: &MarketplaceSection,
    lists: &Lists,
    state: &PageState,
) -> Result<impl View> {
    let sent = state.sent(FORM);
    let days =
        Range { min: 0, max: Some(MarketSettingsRow::MAX_MIN_MEMBER_DAYS.into()) };
    let posts =
        Range { min: 1, max: Some(MarketSettingsRow::MAX_DAILY_POSTS.into()) };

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
                <legend>"Forum and roles"</legend>
                <p class="page-lead">
                    "After a change here, run /admin market in Discord. It puts up the panel members start from and tells you which permissions are missing."
                </p>
                select_row(
                    form: FORM,
                    name: "forum_id",
                    label: "Forum",
                    selected: sent.value("forum_id", settings.forum_id.as_deref()),
                    options: channels(lists, &[ChannelType::GuildForum]),
                    help: Some(
                        "Zayden makes every post here, from a form. Turn off Create Posts for @everyone.",
                    ),
                    error: sent.error("forum_id")
                )
                select_row(
                    form: FORM,
                    name: "trader_role_id",
                    label: "Trader role",
                    selected: sent.value(
                        "trader_role_id",
                        settings.trader_role_id.as_deref(),
                    ),
                    options: roles(lists),
                    help: Some(
                        "Members get it the first time they press Sell, Trade, Buy or I'm interested, once they have been here long enough. Only this role should be able to send messages in posts.",
                    ),
                    error: sent.error("trader_role_id")
                )
                <p class="field-hint">(ROLE_ORDER_NOTE)</p>
            </fieldset>
            <fieldset class="settings-section">
                <legend>"Logs and reports"</legend>
                select_row(
                    form: FORM,
                    name: "log_channel_id",
                    label: "Log channel",
                    selected: sent.value(
                        "log_channel_id",
                        Some(&settings.log_channel_id),
                    ),
                    options: log_channels(lists, true),
                    empty: "Same as the main log",
                    help: Some(
                        "Flagged replies, trades and edits go here, and reports unless you pick a channel for them. Only moderators should see it.",
                    ),
                    error: sent.error("log_channel_id")
                )
                select_row(
                    form: FORM,
                    name: "report_channel_id",
                    label: "Channel for reports",
                    selected: sent.value(
                        "report_channel_id",
                        Some(&settings.report_channel_id),
                    ),
                    options: log_channels(lists, false),
                    empty: "Same as the marketplace log",
                    help: Some(
                        "Keeps reports apart from the rest of the log. Without one they go to the log channel, and with neither, members can't report a post.",
                    ),
                    error: sent.error("report_channel_id")
                )
                select_row(
                    form: FORM,
                    name: "report_role_id",
                    label: "Role for reports",
                    selected: sent.value(
                        "report_role_id",
                        settings.report_role_id.as_deref(),
                    ),
                    options: roles(lists),
                    help: Some(
                        "Zayden mentions this role with every report. Allow anyone to mention it, or give Zayden the permission to mention all roles.",
                    ),
                    error: sent.error("report_role_id")
                )
            </fieldset>
            <fieldset class="settings-section">
                <legend>"Limits"</legend>
                text_row(
                    form: FORM,
                    name: "min_member_days",
                    label: "Days before access",
                    value: sent.value("min_member_days", Some(&settings.min_member_days)),
                    help: Some(
                        "How long someone has to be in the server before they can post, reply or show interest. Joining again starts it over.",
                    ),
                    error: sent.error("min_member_days"),
                    range: Some(days),
                    required: true
                )
                text_row(
                    form: FORM,
                    name: "daily_posts",
                    label: "Posts per member in 24 hours",
                    value: sent.value("daily_posts", Some(&settings.daily_posts)),
                    help: Some("Closed posts count too."),
                    error: sent.error("daily_posts"),
                    range: Some(posts),
                    required: true
                )
                toggle_row(
                    form: FORM,
                    name: "trial_mode",
                    label: "Trial mode",
                    value: sent.flag("trial_mode", settings.trial_mode),
                    help: Some(
                        "While it is on, Zayden only logs what it would remove: replies with an email address, and posts made without the form.",
                    ),
                    error: sent.error("trial_mode")
                )
            </fieldset>
            <fieldset class="settings-section">
                <legend>"Tags"</legend>
                <p class="page-lead">
                    "Zayden tags every post with its type, status and region. It finds the tags of the forum by name, so you only need this for tags with other names. Another forum clears them."
                </p>
                #[key(tag.field)]
                for tag in MARKET_TAGS {
                    let stored = settings.tags.get(tag.key).map(String::as_str);
                    select_row(
                        form: FORM,
                        name: tag.field,
                        label: tag.label,
                        selected: sent.value(tag.field, stored),
                        options: forum_tags(lists),
                        error: sent.error(tag.field)
                    )
                }
            </fieldset>
            save_bar(notice: state.notice_for(FORM))
        </form>
    }
    .boxed())
}
