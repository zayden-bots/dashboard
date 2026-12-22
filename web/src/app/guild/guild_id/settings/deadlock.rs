use ::deadlock::announce::{DEFAULT_MESSAGE, DEFAULT_NEWS_MESSAGE, PLACEHOLDERS};
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::page;
use topcoat::runtime::{PrefetchMode, link_attrs};
use topcoat::view::{View, ViewExt, component, view};
use zayden_app::delivery::DeliveryKind;

use super::announce::{
    ADD_PING_ROLE,
    REMOVE_PING_ROLE,
    ping_roles_section,
    settle_ping_role,
};
use super::fields::channels;
use super::header::switch_module;
use super::state::{Done, PageState, settle};
use super::{Lists, Page, TEXT_KINDS, ensure_path_guild, settings_page};
use crate::app::guild::guild_id::guild_id;
use crate::components::delivery::delivery_fields;
use crate::components::field_row::{
    form_summary,
    select_row,
    textarea_row,
    toggle_row,
};
use crate::components::placeholder_legend::placeholder_legend;
use crate::components::save_bar::save_bar;
use crate::guild::GuildError;
use crate::guild::announce::PingRoleForm;
use crate::guild::deadlock::{
    DeadlockSettingsForm,
    DeadlockSquadForm,
    DeadlockSummariesForm,
    add_deadlock_ping_role,
    remove_deadlock_ping_role,
    save_deadlock_settings,
    save_deadlock_squad,
    save_deadlock_summaries,
};
use crate::guild::delivery::{DeliveryView, delivery_view, take_delivery_choice};
use crate::guild::dto::DeadlockSection;
use crate::nav::path_segment;

const PAGE: Page = Page::Deadlock;
const FORM: &str = "deadlock-settings";
const SUMMARIES_FORM: &str = "deadlock-summaries";
const SQUAD_FORM: &str = "deadlock-squad";

#[page(with(Metadata::new().title("Deadlock - Zayden Dashboard")))]
async fn deadlock(cx: &Cx) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let state = PageState::load(cx);

    Ok(view! { settings_page(guild_id: guild_id, page: PAGE, state: &state) })
}

#[page(POST, with(Metadata::new().title("Deadlock - Zayden Dashboard")))]
async fn save(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let values = pairs.clone();
    let result = save_settings(cx, guild_id, pairs).await;
    let failure = settle(cx, FORM, values, result, &Done {
        page: PAGE.href(guild_id),
        section: Some(FORM),
        message: "Deadlock settings saved.",
    })?;
    let state = PageState::failed(failure);

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

#[page(POST "./module", with(Metadata::new().title("Deadlock - Zayden Dashboard")))]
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

#[page(POST "./summaries", with(Metadata::new().title("Deadlock - Zayden Dashboard")))]
async fn save_summaries(
    cx: &Cx,
    Form(mut pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let values = pairs.clone();
    let result = async {
        let choice = take_delivery_choice(&mut pairs)?;
        let form = DeadlockSummariesForm::from_pairs(pairs)?;
        ensure_path_guild(&form.guild, guild_id)?;
        save_deadlock_summaries(cx, &form, choice).await
    }
    .await;
    let failure = settle(cx, SUMMARIES_FORM, values, result, &Done {
        page: PAGE.href(guild_id),
        section: Some(SUMMARIES_FORM),
        message: "Match summary settings saved.",
    })?;
    let state = PageState::failed(failure);

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

#[page(POST "./squad", with(Metadata::new().title("Deadlock - Zayden Dashboard")))]
async fn save_squad(
    cx: &Cx,
    Form(mut pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let values = pairs.clone();
    let result = async {
        let choice = take_delivery_choice(&mut pairs)?;
        let form = DeadlockSquadForm::from_pairs(pairs)?;
        ensure_path_guild(&form.guild, guild_id)?;
        save_deadlock_squad(cx, &form, choice).await
    }
    .await;
    let failure = settle(cx, SQUAD_FORM, values, result, &Done {
        page: PAGE.href(guild_id),
        section: Some(SQUAD_FORM),
        message: "Squad tracking settings saved.",
    })?;
    let state = PageState::failed(failure);

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

#[page(
    POST "./add-ping-role",
    with(Metadata::new().title("Deadlock - Zayden Dashboard"))
)]
async fn add_ping_role(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let values = pairs.clone();
    let result = async {
        let form = PingRoleForm::from_pairs(pairs)?;
        ensure_path_guild(&form.guild, guild_id)?;
        add_deadlock_ping_role(cx, &form).await
    }
    .await;
    let state = settle_ping_role(cx, PAGE, guild_id, ADD_PING_ROLE, values, result)?;

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

#[page(
    POST "./remove-ping-role",
    with(Metadata::new().title("Deadlock - Zayden Dashboard"))
)]
async fn remove_ping_role(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let values = pairs.clone();
    let result = async {
        let form = PingRoleForm::from_pairs(pairs)?;
        ensure_path_guild(&form.guild, guild_id)?;
        remove_deadlock_ping_role(cx, &form).await
    }
    .await;
    let state =
        settle_ping_role(cx, PAGE, guild_id, REMOVE_PING_ROLE, values, result)?;

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

async fn save_settings(
    cx: &Cx,
    guild_id: &str,
    mut pairs: Vec<(String, String)>,
) -> std::result::Result<(), GuildError> {
    let choice = take_delivery_choice(&mut pairs)?;
    let form = DeadlockSettingsForm::from_pairs(pairs)?;
    ensure_path_guild(&form.guild, guild_id)?;
    save_deadlock_settings(cx, &form, choice).await
}

async fn delivery(
    cx: &Cx,
    guild_id: &str,
    kind: DeliveryKind,
    channel: Option<&str>,
) -> Option<DeliveryView> {
    let id = guild_id.parse::<i64>().ok()?;
    let channel = channel.and_then(|c| c.parse::<i64>().ok()).filter(|c| *c != 0);
    match delivery_view(cx, id, kind, channel).await {
        Ok(view) => Some(view),
        Err(e) => {
            tracing::warn!(guild_id, error = %e, "failed to load the delivery settings");
            None
        },
    }
}

#[component]
pub(super) async fn tab(
    cx: &Cx,
    guild_id: &str,
    settings: &DeadlockSection,
    lists: &Lists,
    state: &PageState,
) -> Result<impl View> {
    let patch_delivery = delivery(
        cx,
        guild_id,
        DeliveryKind::DeadlockPatch,
        settings.channel_id.as_deref(),
    )
    .await;
    let summaries_delivery = delivery(
        cx,
        guild_id,
        DeliveryKind::DeadlockSummary,
        settings.summary_channel_id.as_deref(),
    )
    .await;
    let squad_delivery = delivery(
        cx,
        guild_id,
        DeliveryKind::DeadlockSquad,
        settings.squad_channel_id.as_deref(),
    )
    .await;
    let page = PAGE.href(guild_id);
    let rewards = format!("/guild/{}/rewards", path_segment(guild_id));
    let sent = state.sent(FORM);
    let summaries_sent = state.sent(SUMMARIES_FORM);
    let squad_sent = state.sent(SQUAD_FORM);
    let default_help = format!(
        "Leave empty for the default: {}",
        DEFAULT_MESSAGE.replace('\n', " then ")
    );
    let news_help = format!(
        "Events, cosmetics and other Steam posts that are not patches. Without a custom message they use: {DEFAULT_NEWS_MESSAGE}"
    );

    Ok(view! {
        <form
            id=(FORM)
            method="post"
            action=(page.as_str())
            data-pending=""
            data-dirty-guard=""
        >
            if let Some(message) = sent.summary() {
                form_summary(form: FORM, message: message)
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <fieldset class="settings-section">
                <legend>"Patch notes"</legend>
                <p class="page-lead">
                    "When a Deadlock patch is posted on the forum or Steam, Zayden announces it here with the hero and item changes found between the old and new game builds."
                </p>
                select_row(
                    form: FORM,
                    name: "channel_id",
                    label: "Announcement channel",
                    selected: sent.value("channel_id", settings.channel_id.as_deref()),
                    options: channels(lists, TEXT_KINDS),
                    help: Some(
                        "Leave unset to stop announcing. This also clears the message and roles below.",
                    ),
                    error: sent.error("channel_id")
                )
                if let Some(delivery) = &patch_delivery {
                    delivery_fields(form: FORM, view: delivery)
                }
                textarea_row(
                    form: FORM,
                    name: "message",
                    label: "Message",
                    value: sent.value("message", settings.message.as_deref()),
                    rows: 4,
                    help: Some(&default_help),
                    error: sent.error("message")
                )
                placeholder_legend(entries: PLACEHOLDERS)
                toggle_row(
                    form: FORM,
                    name: "include_news",
                    label: "Also announce Steam news",
                    value: sent.flag("include_news", settings.include_news),
                    help: Some(&news_help),
                    error: sent.error("include_news")
                )
            </fieldset>
            save_bar(notice: state.notice_for(FORM))
        </form>
        ping_roles_section(
            guild_id: guild_id,
            page: PAGE,
            configured: &settings.ping_role_ids,
            has_channel: settings.channel_id.is_some(),
            lists: lists,
            state: state
        )
        <form
            id=(SUMMARIES_FORM)
            method="post"
            action=(format!("{page}/summaries"))
            data-pending=""
            data-dirty-guard=""
        >
            if let Some(message) = summaries_sent.summary() {
                form_summary(form: SUMMARIES_FORM, message: message)
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <fieldset class="settings-section">
                <legend>"Match summaries"</legend>
                <p class="page-lead">
                    "After a match, members who linked Steam and chose to share summaries in this server get a recap posted here."
                </p>
                select_row(
                    form: SUMMARIES_FORM,
                    name: "summary_channel_id",
                    label: "Summary channel",
                    selected: summaries_sent.value(
                        "summary_channel_id",
                        settings.summary_channel_id.as_deref(),
                    ),
                    options: channels(lists, TEXT_KINDS),
                    help: Some("Leave unset to stop posting summaries here."),
                    error: summaries_sent.error("summary_channel_id")
                )
                if let Some(delivery) = &summaries_delivery {
                    delivery_fields(form: SUMMARIES_FORM, view: delivery)
                }
            </fieldset>
            save_bar(notice: state.notice_for(SUMMARIES_FORM))
        </form>
        <form
            id=(SQUAD_FORM)
            method="post"
            action=(format!("{page}/squad"))
            data-pending=""
            data-dirty-guard=""
        >
            if let Some(message) = squad_sent.summary() {
                form_summary(form: SQUAD_FORM, message: message)
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <fieldset class="settings-section">
                <legend>"Squad tracking"</legend>
                <p class="page-lead">
                    "Members who link Steam and run `/deadlock squad join` get rank changes and win/loss streaks posted here."
                </p>
                select_row(
                    form: SQUAD_FORM,
                    name: "squad_channel_id",
                    label: "Squad channel",
                    selected: squad_sent.value(
                        "squad_channel_id",
                        settings.squad_channel_id.as_deref(),
                    ),
                    options: channels(lists, TEXT_KINDS),
                    help: Some("Leave unset to stop posting squad updates here."),
                    error: squad_sent.error("squad_channel_id")
                )
                if let Some(delivery) = &squad_delivery {
                    delivery_fields(form: SQUAD_FORM, view: delivery)
                }
                <p class="field-hint">
                    "A squad leaderboard that stays up to date can be posted from the "
                    <a (link_attrs(cx, rewards.as_str(), PrefetchMode::Intent))>
                        "Rewards"
                    </a>
                    " page."
                </p>
            </fieldset>
            save_bar(notice: state.notice_for(SQUAD_FORM))
        </form>
    }
    .boxed())
}
