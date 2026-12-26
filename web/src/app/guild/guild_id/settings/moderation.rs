use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::page;
use topcoat::view::{View, ViewExt, component, view};

use super::header::switch_module;
use super::state::{Done, PageState, settle};
use super::{Page, ensure_path_guild, settings_page};
use crate::app::guild::guild_id::guild_id;
use crate::components::field_row::{form_summary, toggle_row};
use crate::components::save_bar::save_bar;
use crate::guild::GuildError;
use crate::guild::dto::ModerationSection;
use crate::guild::settings::{ModerationSettingsForm, save_moderation_settings};

const PAGE: Page = Page::Moderation;
const FORM: &str = "moderation-settings";

#[page(with(Metadata::new().title("Moderation - Zayden Dashboard")))]
async fn moderation(cx: &Cx) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let state = PageState::load(cx);

    Ok(view! { settings_page(guild_id: guild_id, page: PAGE, state: &state) })
}

#[page(POST, with(Metadata::new().title("Moderation - Zayden Dashboard")))]
async fn save(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let values = pairs.clone();
    let result = save_moderation(cx, guild_id, pairs).await;
    let failure = settle(cx, FORM, values, result, &Done {
        page: PAGE.href(guild_id),
        section: Some(FORM),
        message: "Moderation settings saved.",
    })?;
    let state = PageState::failed(failure);

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

#[page(POST "./module", with(Metadata::new().title("Moderation - Zayden Dashboard")))]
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

async fn save_moderation(
    cx: &Cx,
    guild_id: &str,
    pairs: Vec<(String, String)>,
) -> std::result::Result<(), GuildError> {
    let form = ModerationSettingsForm::from_pairs(pairs)?;
    ensure_path_guild(&form.guild, guild_id)?;
    save_moderation_settings(cx, &form).await
}

#[component]
pub(super) async fn tab(
    cx: &Cx,
    guild_id: &str,
    settings: &ModerationSection,
    state: &PageState,
) -> Result<impl View> {
    let sent = state.sent(FORM);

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
                <legend>"Lifted bans"</legend>
                <p class="page-lead">
                    "When staff lift a ban, the member's infraction points can drop by 1 a day, starting from 5 at most. That is a trial period: a new infraction stops the drop, and the points that are left count towards the next penalty. Or the points can go to 0 at once. Bans lifted by the honeypot don't count."
                </p>
                toggle_row(
                    form: FORM,
                    name: "reset_lifted_bans",
                    label: "Points after a lifted ban",
                    value: sent.flag("reset_lifted_bans", settings.reset_lifted_bans),
                    on_label: "Go to 0 at once",
                    off_label: "Drop by 1 a day",
                    help: Some(
                        "Applies to bans lifted from now on. Zayden needs the View Audit Log permission to notice them.",
                    ),
                    error: sent.error("reset_lifted_bans")
                )
            </fieldset>
            save_bar(notice: state.notice_for(FORM))
        </form>
    }
    .boxed())
}
