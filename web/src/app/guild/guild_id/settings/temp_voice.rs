use topcoat::Result;
use topcoat::context::Cx;
use topcoat::metadata::Metadata;
use topcoat::router::content::Form;
use topcoat::router::page;
use topcoat::view::{View, ViewExt, component, view};
use twilight_model::channel::ChannelType;

use super::fields::{channels, roles as role_choices};
use super::state::{Done, PageState, settle};
use super::{Lists, Page, ensure_path_guild, settings_page};
use crate::app::guild::guild_id::guild_id;
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::confirm_dialog::confirm_dialog;
use crate::components::data_table::{data_cell, data_row, data_table};
use crate::components::field_row::{form_summary, select_row};
use crate::components::flash::flash;
use crate::components::pickers::{Role, SelectOption};
use crate::components::save_bar::save_bar;
use crate::guild::GuildError;
use crate::guild::dto::TempVoiceSection;
use crate::guild::settings::{
    CreatorChannelForm,
    MAX_PERSISTENT_ROLES,
    PersistentRoleForm,
    TempVoiceSettingsForm,
    add_persistent_role,
    create_temp_voice_creator_channel,
    remove_persistent_role,
    save_temp_voice_settings,
};

const PAGE: Page = Page::TempVoice;
const FORM: &str = "temp-voice-settings";
const CREATE: &str = "temp-voice-create";
const ROLES_SECTION: &str = "persistent-roles";
const ADD_ROLE: &str = "add-persistent-role";
const REMOVE_ROLE: &str = "remove-persistent-role";
const CATEGORIES: &[ChannelType] = &[ChannelType::GuildCategory];
const VOICE: &[ChannelType] = &[ChannelType::GuildVoice];

#[page(with(Metadata::new().title("Temp voice - Zayden Dashboard")))]
async fn temp_voice(cx: &Cx) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let state = PageState::load(cx);

    Ok(view! { settings_page(guild_id: guild_id, page: PAGE, state: &state) })
}

#[page(POST, with(Metadata::new().title("Temp voice - Zayden Dashboard")))]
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
        message: "Temp voice settings saved.",
    })?;
    let state = PageState::failed(failure);

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

#[page(POST "./create", with(Metadata::new().title("Temp voice - Zayden Dashboard")))]
async fn create(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let values = pairs.clone();
    let result = create_channel(cx, guild_id, pairs).await;
    let failure = settle(cx, CREATE, values, result, &Done {
        page: PAGE.href(guild_id),
        section: Some(FORM),
        message: "Creator channel created.",
    })?;
    let state = PageState::failed(failure);

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

#[page(
    POST "./add-persistent-role",
    with(Metadata::new().title("Temp voice - Zayden Dashboard"))
)]
async fn add_role(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let values = pairs.clone();
    let result = async {
        let form = PersistentRoleForm::from_pairs(pairs)?;
        ensure_path_guild(&form.guild, guild_id)?;
        add_persistent_role(cx, &form).await
    }
    .await;
    let failure = settle(cx, ADD_ROLE, values, result, &Done {
        page: PAGE.href(guild_id),
        section: Some(ROLES_SECTION),
        message: "Role added.",
    })?;
    let state = PageState::failed(failure);

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

#[page(
    POST "./remove-persistent-role",
    with(Metadata::new().title("Temp voice - Zayden Dashboard"))
)]
async fn remove_role(
    cx: &Cx,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Result<impl View> {
    let guild_id: &str = guild_id(cx);
    let values = pairs.clone();
    let result = async {
        let form = PersistentRoleForm::from_pairs(pairs)?;
        ensure_path_guild(&form.guild, guild_id)?;
        remove_persistent_role(cx, &form).await
    }
    .await;
    let failure = settle(cx, REMOVE_ROLE, values, result, &Done {
        page: PAGE.href(guild_id),
        section: Some(ROLES_SECTION),
        message: "Role removed.",
    })?;
    let state = PageState::failed(failure);

    Ok(view! {
        (state.status())
        settings_page(guild_id: guild_id, page: PAGE, state: &state)
    })
}

async fn save_settings(
    cx: &Cx,
    guild_id: &str,
    pairs: Vec<(String, String)>,
) -> std::result::Result<(), GuildError> {
    let form = TempVoiceSettingsForm::from_pairs(pairs)?;
    ensure_path_guild(&form.guild, guild_id)?;
    save_temp_voice_settings(cx, &form).await
}

async fn create_channel(
    cx: &Cx,
    guild_id: &str,
    pairs: Vec<(String, String)>,
) -> std::result::Result<(), GuildError> {
    let form = CreatorChannelForm::from_pairs(pairs)?;
    ensure_path_guild(&form.guild, guild_id)?;
    create_temp_voice_creator_channel(cx, &form).await
}

#[component]
pub(super) async fn tab(
    cx: &Cx,
    guild_id: &str,
    settings: &TempVoiceSection,
    lists: &Lists,
    state: &PageState,
) -> Result<impl View> {
    let saved = state.sent(FORM);
    let created = state.sent(CREATE);
    let category = settings.category.as_deref();
    let create_action = format!("{}/create", PAGE.href(guild_id));

    Ok(view! {
        <form
            id=(FORM)
            method="post"
            action=(PAGE.href(guild_id))
            data-pending=""
            data-dirty-guard=""
        >
            if let Some(message) = saved.summary() {
                form_summary(form: FORM, message: message)
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <fieldset class="settings-section">
                <legend>"Channels"</legend>
                <p class="page-lead">
                    "Members join the creator channel to get a voice channel of their own in the category."
                </p>
                select_row(
                    form: FORM,
                    name: "temp_voice_category",
                    label: "Category",
                    selected: saved.value("temp_voice_category", category),
                    options: channels(lists, CATEGORIES),
                    error: saved.error("temp_voice_category")
                )
                select_row(
                    form: FORM,
                    name: "temp_voice_creator_channel",
                    label: "Creator channel",
                    selected: saved.value(
                        "temp_voice_creator_channel",
                        settings.creator_channel.as_deref(),
                    ),
                    options: channels(lists, VOICE),
                    error: saved.error("temp_voice_creator_channel")
                )
            </fieldset>
            save_bar(notice: state.notice_for(FORM))
        </form>
        <form id=(CREATE) method="post" action=(create_action.as_str()) data-pending="">
            if let Some(message) = created.summary() {
                form_summary(form: CREATE, message: message, outcome: "Not created")
            }
            <input type="hidden" name="guild" value=(guild_id)>
            <fieldset class="settings-section">
                <legend>"Create a creator channel"</legend>
                <p class="page-lead">
                    "No creator channel yet? Zayden can make one in a category and point the settings above at it."
                </p>
                select_row(
                    form: CREATE,
                    name: "temp_voice_category",
                    label: "Create it in",
                    selected: created.value("temp_voice_category", category),
                    options: channels(lists, CATEGORIES),
                    error: created.error("temp_voice_category")
                )
                <div class="form-actions">
                    <button
                        type="submit"
                        class=(button_variants(ButtonVariant::Secondary, ButtonSize::Md))
                        data-pending-label="Creating\u{2026}"
                    >
                        "Create creator channel"
                    </button>
                </div>
            </fieldset>
        </form>
        persistent_roles(
            guild_id: guild_id,
            configured: &settings.persistent_role_ids,
            lists: lists,
            state: state
        )
    }
    .boxed())
}

struct RoleRow {
    id: String,
    name: String,
}

#[component]
async fn persistent_roles(
    cx: &Cx,
    guild_id: &str,
    configured: &[String],
    lists: &Lists,
    state: &PageState,
) -> Result<impl View> {
    let known: &[Role] = lists.roles().unwrap_or_default();
    let rows: Vec<RoleRow> = configured
        .iter()
        .map(|id| RoleRow {
            id: id.clone(),
            name: known.iter().find(|role| role.id == *id).map_or_else(
                || format!("@unknown ({id})"),
                |role| format!("@{}", role.name),
            ),
        })
        .collect();
    let choices = role_choices(lists).map(|options| {
        options
            .into_iter()
            .filter(|option| !configured.contains(&option.value))
            .collect::<Vec<SelectOption>>()
    });
    let href = PAGE.href(guild_id);
    let add_action = format!("{href}/{ADD_ROLE}");
    let remove_action = format!("{href}/{REMOVE_ROLE}");
    let added = state.sent(ADD_ROLE);
    let removed = state.sent(REMOVE_ROLE);
    let full = configured.len() >= MAX_PERSISTENT_ROLES;

    Ok(view! {
        <section
            class="settings-section"
            id=(ROLES_SECTION)
            aria-labelledby="persistent-roles-title"
        >
            <h2 class="label" id="persistent-roles-title">"Persistent channels"</h2>
            <p class="page-lead">
                "A persistent channel stays when everyone leaves, and its owner can't change. Staff with Manage Channels can make any channel persistent with `/voice persist`."
            </p>
            <p class="page-lead">
                "Members with a role below can do it too, for one channel of their own at a time."
            </p>
            flash(notice: state.notice_for(ROLES_SECTION))
            if full {
                <p class="page-lead">
                    (format!(
                        "All {MAX_PERSISTENT_ROLES} role slots are in use. Remove one to add another.",
                    ))
                </p>
            } else {
                <form
                    id=(ADD_ROLE)
                    method="post"
                    action=(add_action.as_str())
                    data-pending=""
                >
                    if let Some(message) = added.summary() {
                        form_summary(
                            form: ADD_ROLE,
                            message: message,
                            outcome: "Not added"
                        )
                    }
                    <input type="hidden" name="guild" value=(guild_id)>
                    select_row(
                        form: ADD_ROLE,
                        name: "role_id",
                        label: "Allow a role",
                        selected: added.value("role_id", None),
                        options: choices,
                        error: added.error("role_id")
                    )
                    <div class="form-actions">
                        <button
                            type="submit"
                            class=(button_variants(
                                ButtonVariant::Secondary,
                                ButtonSize::Md,
                            ))
                            data-pending-label="Adding\u{2026}"
                        >
                            "Add role"
                        </button>
                    </div>
                </form>
            }
            if let Some(message) = removed.summary() {
                form_summary(
                    form: REMOVE_ROLE,
                    message: message,
                    outcome: "Not removed"
                )
            }
            if rows.is_empty() {
                <p class="page-lead">"Only staff can make channels persistent."</p>
            } else {
                data_table(
                    caption: "Roles that can make channels persistent",
                    columns: &["Role", "Action"],
                    #[key(row.id.as_str())]
                    for row in &rows {
                        let confirm_title = format!("Stop allowing {}?", row.name);
                        let trigger_label = format!("Remove role {}", row.name);
                        data_row(
                            data_cell(label: "Role", header: true, (row.name.as_str()))
                            data_cell(
                                label: "Action",
                                <form
                                    method="post"
                                    action=(remove_action.as_str())
                                    data-pending=""
                                >
                                    <input type="hidden" name="guild" value=(guild_id)>
                                    <input
                                        type="hidden"
                                        name="role_id"
                                        value=(row.id.as_str())
                                    >
                                    confirm_dialog(
                                        trigger: "Remove",
                                        title: &confirm_title,
                                        description: Some(
                                            "Channels its members already made persistent stay that way.",
                                        ),
                                        confirm: "Remove role",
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
