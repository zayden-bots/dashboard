use party::deck::{DeckEntry, Review, Source};
use party::trivia::Period;
use party::{PromptKind, Trivia};
use topcoat::Result;
use topcoat::context::Cx;
use topcoat::runtime::{PrefetchMode, link_attrs};
use topcoat::view::{View, ViewExt, attributes, component, view};

use super::{ADD_FORM, DECK, EDIT_FORM, PAGE, PartyAction, kind_label};
use crate::app::guild::guild_id::engagement::action::{
    form_action,
    page_href,
    path_segment,
};
use crate::app::guild::guild_id::engagement::state::PageState;
use crate::components::badge::{BadgeVariant, badge};
use crate::components::button::{ButtonSize, ButtonVariant, button_variants};
use crate::components::data_table::{data_cell, data_row, data_table};
use crate::components::empty_state::empty_state;
use crate::components::field_row::{Range, form_summary, text_row, textarea_row};
use crate::components::pagination::{
    pagination,
    pagination_content,
    pagination_item,
    pagination_link,
    pagination_next,
    pagination_previous,
};
use crate::components::radio_group::{radio_group, radio_group_item};
use crate::components::save_bar::save_bar;
use crate::components::select::select;
use crate::engagement::party::{DeckPage, PartySeat, PartyView};

const TABLE_COLUMNS: &[&str] = &["Prompt", "Status", "Actions"];

#[component]
pub(super) async fn deck_section(
    cx: &Cx,
    guild_id: &str,
    current: &PartySeat,
    deck: &DeckPage,
    party_view: PartyView,
    state: &PageState,
) -> Result<impl View> {
    let kinds = PromptKind::ALL;

    Ok(view! {
        <section class="settings-section" id=(DECK) aria-labelledby="party-deck-title">
            <h2 class="label" id="party-deck-title">"Deck"</h2>
            <form
                method="get"
                action=(page_href(guild_id, PAGE))
                class="flex flex-wrap items-end gap-2"
            >
                <input type="hidden" name="bot" value=(current.slot.as_str())>
                <div class="field-row">
                    <label class="field-label" for="party-kind">"Game type"</label>
                    select(
                        attrs: attributes! { id="party-kind" name="kind" },
                        #[key(kind.as_str())]
                        for kind in &kinds {
                            <option value=(kind.as_str()) selected=(*kind == deck.kind)>
                                (kind_label(*kind))
                            </option>
                        }
                    )
                </div>
                <button
                    type="submit"
                    class=(button_variants(ButtonVariant::Secondary, ButtonSize::Md))
                >
                    "Show"
                </button>
            </form>
            prompt_editor(
                guild_id: guild_id,
                current: current,
                deck: deck,
                party_view: party_view,
                state: state
            )
            guild_table(guild_id: guild_id, current: current, deck: deck)
            shared_table(guild_id: guild_id, current: current, deck: deck)
        </section>
    }
    .boxed())
}

#[component]
async fn prompt_editor(
    cx: &Cx,
    guild_id: &str,
    current: &PartySeat,
    deck: &DeckPage,
    party_view: PartyView,
    state: &PageState,
) -> Result<impl View> {
    let segment = path_segment(guild_id);
    let target = party_view.edit.and_then(|id| {
        deck.guild_rows
            .iter()
            .chain(&deck.global_rows)
            .find(|entry| entry.prompt.id == id)
    });
    let (action, form, heading, help) = match target {
        Some(entry) if entry.source != Source::Global => {
            (PartyAction::Edit, EDIT_FORM, "Edit your prompt", None)
        },
        Some(entry) if entry.replaced_by.is_none() => (
            PartyAction::Replace,
            EDIT_FORM,
            "Edit for this server",
            Some(
                "Your version replaces this prompt here only and is sent for review.",
            ),
        ),
        _ => (
            PartyAction::Add,
            ADD_FORM,
            "Add a prompt",
            Some(
                "New prompts work in this server right away and are sent for review for the shared deck.",
            ),
        ),
    };
    let editing = target.filter(|_| action != PartyAction::Add);
    let sent = state.sent(form);
    let trivia = editing
        .and_then(|entry| entry.prompt.trivia.as_ref())
        .filter(|_| deck.kind == PromptKind::Trivia);
    let stored_body = editing.map_or_default(|entry| entry.prompt.body.as_str());
    let stored_choices: &[String] = match trivia {
        Some(Trivia::Choice { choices, .. }) => choices.as_slice(),
        _ => &[],
    };
    let stored_answer = match trivia {
        Some(Trivia::Choice { answer, .. }) => (answer + 1).to_string(),
        _ => String::new(),
    };
    let stored_accepted = match trivia {
        Some(Trivia::Open { accepted }) => accepted.join("\n"),
        _ => String::new(),
    };
    let stored_format = match trivia {
        Some(Trivia::Open { .. }) => "open",
        _ => "choice",
    };
    let formats = [("choice", "Multiple choice"), ("open", "Open-ended")];
    let body_help = (deck.kind == PromptKind::Wyr)
        .then_some("Write both options separated by ` || `.");
    let is_trivia = deck.kind == PromptKind::Trivia;
    let slots = [1_usize, 2, 3, 4];
    let cancel = PartyView {
        bot: current.slot,
        kind: deck.kind,
        page: deck.page,
        edit: None,
        ..party_view
    }
    .href(&segment);

    Ok(view! {
        <div id="prompt-editor">
            <h3 class="label">(heading)</h3>
            if let Some(help) = help {
                <p class="page-lead">(help)</p>
            }
            if editing.is_none() {
                if let Some(message) = state.sent(EDIT_FORM).summary() {
                    form_summary(form: EDIT_FORM, message: message)
                }
            }
            <form
                method="post"
                action=(form_action(guild_id, PAGE, action))
                data-pending=""
                data-dirty-guard=""
            >
                if let Some(message) = sent.summary() {
                    form_summary(form: form, message: message)
                }
                <input type="hidden" name="guild" value=(guild_id)>
                <input type="hidden" name="bot" value=(current.slot.as_str())>
                <input type="hidden" name="kind" value=(deck.kind.as_str())>
                if let Some(entry) = editing {
                    <input type="hidden" name="id" value=(entry.prompt.id.to_string())>
                }
                textarea_row(
                    form: form,
                    name: "body",
                    label: "Prompt",
                    value: sent.value("body", stored_body),
                    rows: 3,
                    required: true,
                    help: body_help,
                    error: sent.error("body")
                )
                if is_trivia {
                    <div class="field-row">
                        <span class="field-label" id="party-format-label">
                            "Format"
                        </span>
                        radio_group(
                            attrs: attributes! { aria-labelledby="party-format-label" },
                            #[key(value)]
                            for (value, text) in &formats {
                                let id = format!("party-format-{value}");
                                <div class="flex items-center gap-2">
                                    radio_group_item(
                                        attrs: attributes! {
                                            id=(id.as_str())
                                            name="format"
                                            value=(*value)
                                            checked=(*value == sent.value("format", stored_format))
                                        }
                                    )
                                    <label for=(id.as_str())>(*text)</label>
                                </div>
                            }
                        )
                    </div>
                    #[key(slot)]
                    for slot in &slots {
                        let name = format!("choice_{slot}");
                        let label = format!("Choice {slot}");
                        let stored = stored_choices
                            .get(slot.saturating_sub(1))
                            .map_or("", String::as_str);
                        text_row(
                            form: form,
                            name: &name,
                            label: &label,
                            value: sent.value(&name, stored),
                            max_length: Some(100),
                            required: *slot <= 2,
                            error: sent.error(&name)
                        )
                    }
                    text_row(
                        form: form,
                        name: "answer",
                        label: "Correct choice (1-4)",
                        value: sent.value("answer", &stored_answer),
                        range: Some(Range { min: 1, max: Some(4) }),
                        error: sent.error("answer")
                    )
                    textarea_row(
                        form: form,
                        name: "accepted",
                        label: "Accepted answers (one per line)",
                        value: sent.value("accepted", &stored_accepted),
                        rows: 4,
                        error: sent.error("accepted")
                    )
                }
                save_bar(notice: state.notice_for(DECK))
                if editing.is_some() {
                    <div class="form-actions">
                        <a
                            class=(button_variants(
                                ButtonVariant::Secondary,
                                ButtonSize::Md,
                            ))
                            (link_attrs(cx, cancel, PrefetchMode::Intent))
                        >
                            "Cancel"
                        </a>
                    </div>
                }
            </form>
        </div>
    }
    .boxed())
}

#[component]
async fn prompt_text(cx: &Cx, entry: &DeckEntry) -> Result<impl View> {
    Ok(view! {
        <p class="m-0">(entry.prompt.body.as_str())</p>
        match &entry.prompt.trivia {
            Some(Trivia::Choice { choices, answer }) => <ol class="m-0 pl-5">
                #[key(index)]
                for (index, choice) in choices.iter().enumerate() {
                    <li>
                        (choice.as_str())
                        if index == *answer {
                            " ✓"
                        }
                    </li>
                }
            </ol>,
            Some(Trivia::Open { accepted }) => <p class="m-0">
                (format!("Open-ended \u{b7} accepts: {}", accepted.join(" / ")))
            </p>,
            None => "",
        }
    })
}

#[component]
async fn row_fields(
    cx: &Cx,
    guild_id: &str,
    bot: &str,
    kind: &str,
    id: i64,
) -> Result<impl View> {
    Ok(view! {
        <input type="hidden" name="guild" value=(guild_id)>
        <input type="hidden" name="bot" value=(bot)>
        <input type="hidden" name="kind" value=(kind)>
        <input type="hidden" name="id" value=(id.to_string())>
    })
}

#[component]
async fn guild_table(
    cx: &Cx,
    guild_id: &str,
    current: &PartySeat,
    deck: &DeckPage,
) -> Result<impl View> {
    let segment = path_segment(guild_id);

    Ok(view! {
        <h3 class="label">"This server's prompts"</h3>
        if deck.guild_rows.is_empty() {
            empty_state(
                title: "No custom prompts yet",
                text: "Prompts you add or edit for this server show up here."
            )
        } else {
            data_table(
                caption: "This server's prompts",
                columns: TABLE_COLUMNS,
                #[key(entry.prompt.id)]
                for entry in &deck.guild_rows {
                    let edit_href = PartyView {
                        bot: current.slot,
                        kind: deck.kind,
                        page: deck.page,
                        edit: Some(entry.prompt.id),
                        trivia_period: Period::All,
                        trivia_page: 0,
                    }.href(&segment);
                    guild_row(
                        guild_id: guild_id,
                        current: current,
                        deck: deck,
                        entry: entry,
                        edit_href: edit_href
                    )
                }
            )
        }
    })
}

#[component]
async fn guild_row(
    cx: &Cx,
    guild_id: &str,
    current: &PartySeat,
    deck: &DeckPage,
    entry: &DeckEntry,
    edit_href: String,
) -> Result<impl View> {
    let toggle = if entry.active {
        form_action(guild_id, PAGE, PartyAction::Deactivate)
    } else {
        form_action(guild_id, PAGE, PartyAction::Reactivate)
    };
    let toggle_label = if entry.active { "Turn off" } else { "Turn on" };

    Ok(view! {
        data_row(
            data_cell(label: "Prompt", header: true, prompt_text(entry: entry))
            data_cell(
                label: "Status",
                <div class="flex flex-wrap gap-1">
                    match entry.source {
                        Source::Replacement { replaces } => badge(
                            variant: BadgeVariant::Secondary,
                            (format!("Edits #{replaces}"))
                        ),
                        Source::Custom | Source::Global => badge(
                            variant: BadgeVariant::Secondary,
                            "Custom"
                        ),
                    }
                    match entry.review {
                        Review::Pending => badge(
                            variant: BadgeVariant::Outline,
                            "Pending review"
                        ),
                        Review::Promoted => badge(
                            variant: BadgeVariant::Primary,
                            "In shared deck"
                        ),
                        Review::Rejected => badge(
                            variant: BadgeVariant::Destructive,
                            "Not accepted"
                        ),
                        Review::None => "",
                    }
                    if !entry.active {
                        badge(variant: BadgeVariant::Destructive, "Off")
                    }
                </div>
            )
            data_cell(
                label: "Actions",
                <div class="flex flex-wrap items-center gap-2">
                    <a
                        class=(button_variants(ButtonVariant::Secondary, ButtonSize::Md))
                        (link_attrs(cx, edit_href, PrefetchMode::Intent))
                    >
                        "Edit"
                    </a>
                    <form method="post" action=(toggle) data-pending="">
                        row_fields(
                            guild_id: guild_id,
                            bot: current.slot.as_str(),
                            kind: deck.kind.as_str(),
                            id: entry.prompt.id
                        )
                        <button
                            type="submit"
                            class=(button_variants(
                                ButtonVariant::Secondary,
                                ButtonSize::Md,
                            ))
                        >
                            (toggle_label)
                        </button>
                    </form>
                </div>
            )
        )
    })
}

#[component]
async fn shared_table(
    cx: &Cx,
    guild_id: &str,
    current: &PartySeat,
    deck: &DeckPage,
) -> Result<impl View> {
    let segment = path_segment(guild_id);
    let (empty_title, empty_text) = if deck.page > 1 {
        ("No more prompts", "There are no more shared prompts on this page.")
    } else {
        (
            "The shared deck is empty",
            "There are no shared prompts for this game type yet.",
        )
    };

    Ok(view! {
        <h3 class="label">"Shared deck"</h3>
        if deck.global_rows.is_empty() {
            empty_state(title: empty_title, text: empty_text)
        } else {
            data_table(
                caption: "Shared deck",
                columns: TABLE_COLUMNS,
                #[key(entry.prompt.id)]
                for entry in &deck.global_rows {
                    let edit_href = PartyView {
                        bot: current.slot,
                        kind: deck.kind,
                        page: deck.page,
                        edit: Some(entry.prompt.id),
                        trivia_period: Period::All,
                        trivia_page: 0,
                    }.href(&segment);
                    shared_row(
                        guild_id: guild_id,
                        current: current,
                        deck: deck,
                        entry: entry,
                        edit_href: edit_href
                    )
                }
            )
        }
        if deck.page > 1 || deck.has_next {
            deck_pager(guild_id: guild_id, current: current, deck: deck)
        }
    })
}

#[component]
async fn shared_row(
    cx: &Cx,
    guild_id: &str,
    current: &PartySeat,
    deck: &DeckPage,
    entry: &DeckEntry,
    edit_href: String,
) -> Result<impl View> {
    let toggle = if entry.hidden {
        form_action(guild_id, PAGE, PartyAction::Unhide)
    } else {
        form_action(guild_id, PAGE, PartyAction::Hide)
    };
    let toggle_label = if entry.hidden { "Show" } else { "Hide" };
    let replaced = entry.replaced_by.is_some();

    Ok(view! {
        data_row(
            data_cell(label: "Prompt", header: true, prompt_text(entry: entry))
            data_cell(
                label: "Status",
                <div class="flex flex-wrap gap-1">
                    if entry.hidden {
                        badge(variant: BadgeVariant::Outline, "Hidden")
                    }
                    if replaced {
                        badge(variant: BadgeVariant::Secondary, "Replaced")
                    }
                </div>
            )
            data_cell(
                label: "Actions",
                <div class="flex flex-wrap items-center gap-2">
                    if !replaced {
                        <a
                            class=(button_variants(
                                ButtonVariant::Secondary,
                                ButtonSize::Md,
                            ))
                            (link_attrs(cx, edit_href, PrefetchMode::Intent))
                        >
                            "Edit for this server"
                        </a>
                    }
                    <form method="post" action=(toggle) data-pending="">
                        row_fields(
                            guild_id: guild_id,
                            bot: current.slot.as_str(),
                            kind: deck.kind.as_str(),
                            id: entry.prompt.id
                        )
                        <button
                            type="submit"
                            class=(button_variants(
                                ButtonVariant::Secondary,
                                ButtonSize::Md,
                            ))
                        >
                            (toggle_label)
                        </button>
                    </form>
                </div>
            )
        )
    })
}

#[component]
async fn deck_pager(
    cx: &Cx,
    guild_id: &str,
    current: &PartySeat,
    deck: &DeckPage,
) -> Result<impl View> {
    let segment = path_segment(guild_id);
    let at = |page: usize| {
        PartyView {
            bot: current.slot,
            kind: deck.kind,
            page,
            edit: None,
            trivia_period: Period::All,
            trivia_page: 0,
        }
        .href(&segment)
    };
    let previous = (deck.page > 1).then(|| at(deck.page - 1));
    let next = deck.has_next.then(|| at(deck.page.saturating_add(1)));
    let here = at(deck.page);

    Ok(view! {
        pagination(
            attrs: attributes! { class="mt-5" },
            pagination_content(
                if let Some(href) = previous {
                    pagination_item(
                        pagination_previous(
                            attrs: link_attrs(cx, href, PrefetchMode::Intent)
                        )
                    )
                }
                pagination_item(
                    pagination_link(
                        active: true,
                        attrs: link_attrs(cx, here, PrefetchMode::Intent),
                        (deck.page)
                    )
                )
                if let Some(href) = next {
                    pagination_item(
                        pagination_next(
                            attrs: link_attrs(cx, href, PrefetchMode::Intent)
                        )
                    )
                }
            )
        )
    })
}
