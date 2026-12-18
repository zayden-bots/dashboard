use std::collections::HashSet;

use party::trivia::Period;
use party::{PromptKind, Rating, Trivia};
use web::app::guild::guild_id::engagement::party_actions;
use web::engagement::EngagementError;
use web::engagement::party::{
    KindsForm,
    PartyView,
    PromptForm,
    PromptRefForm,
    slot_rating,
};
use web::engagement::trivia::TriviaForm;
use zayden_app::applications::Slot;

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn trivia_pairs(choices: [&str; 4], answer: &str) -> Vec<(String, String)> {
    let [first, second, third, fourth] = choices;

    pairs(&[
        ("guild", "7"),
        ("bot", "zayden"),
        ("kind", "trivia"),
        ("body", "Capital of France?"),
        ("choice_1", first),
        ("choice_2", second),
        ("choice_3", third),
        ("choice_4", fourth),
        ("answer", answer),
    ])
}

#[test]
fn trivia_form_carries_review_correct() {
    let form = TriviaForm::from_pairs(pairs(&[
        ("guild", "7"),
        ("bot", "zayden"),
        ("reveal_secs", "30"),
        ("review_channel_id", ""),
        ("review_correct", "true"),
        ("weekly_role_id", ""),
        ("monthly_role_id", ""),
    ]))
    .unwrap();
    assert_eq!(form.review_correct, "true");
}

#[test]
fn each_slot_has_one_rating() {
    assert_eq!(slot_rating(Slot::Zayden), Rating::Teen);
    assert_eq!(slot_rating(Slot::Maria), Rating::Adult);
}

#[test]
fn kinds_form_takes_zero_or_many_enabled() {
    let none =
        KindsForm::from_pairs(pairs(&[("guild", "7"), ("bot", "zayden")])).unwrap();
    assert_eq!(none.enabled, []);

    let some = KindsForm::from_pairs(pairs(&[
        ("guild", "7"),
        ("enabled", "dare"),
        ("bot", "maria"),
        ("enabled", "truth"),
    ]))
    .unwrap();
    assert_eq!(some.enabled, [PromptKind::Dare, PromptKind::Truth]);
    assert_eq!(some.bot, "maria");
}

#[test]
fn kinds_form_rejects_bad_shapes() {
    let base = [("guild", "7"), ("bot", "zayden")];
    let with = |extra: &[(&str, &str)]| {
        let mut all = base.to_vec();
        all.extend_from_slice(extra);
        KindsForm::from_pairs(pairs(&all))
    };

    assert_eq!(with(&[("enabled", "nope")]), Err(EngagementError::Invalid("kind")));
    assert_eq!(
        with(&[("enabled", "truth"), ("enabled", "truth")]),
        Err(EngagementError::DuplicateField("enabled".to_owned()))
    );
    assert_eq!(
        with(&[("rating", "adult")]),
        Err(EngagementError::UnknownField("rating".to_owned()))
    );
    assert_eq!(
        KindsForm::from_pairs(pairs(&[("guild", "7")])),
        Err(EngagementError::MissingField("bot"))
    );
}

#[test]
fn prompt_form_reads_a_minimal_prompt() {
    let form = PromptForm::from_pairs(pairs(&[
        ("guild", "7"),
        ("bot", "zayden"),
        ("kind", "truth"),
        ("body", "  Ever lied?  "),
    ]))
    .unwrap();

    assert_eq!(form.kind, PromptKind::Truth);
    assert_eq!(form.id, None);
    assert_eq!(form.body, "  Ever lied?  ");
    assert_eq!(form.trivia, None);
}

#[test]
fn prompt_form_keeps_filled_trivia_choices_in_slot_order() {
    let form =
        PromptForm::from_pairs(trivia_pairs(["a", "b", "", "d"], "4")).unwrap();

    assert_eq!(
        form.trivia,
        Some(Trivia::Choice {
            choices: vec!["a".to_owned(), "b".to_owned(), "d".to_owned()],
            answer: 2
        })
    );
}

#[test]
fn prompt_form_builds_open_trivia_from_accepted_lines() {
    let form = PromptForm::from_pairs(pairs(&[
        ("guild", "7"),
        ("bot", "zayden"),
        ("kind", "trivia"),
        ("body", "Capital of France?"),
        ("format", "open"),
        ("accepted", " Paris \r\n\r\nparis france\n"),
    ]))
    .unwrap();

    assert_eq!(
        form.trivia,
        Some(Trivia::Open {
            accepted: vec!["Paris".to_owned(), "paris france".to_owned()]
        })
    );
}

#[test]
fn prompt_form_rejects_mixed_open_and_choice_fields() {
    let with = |extra: (&str, &str)| {
        PromptForm::from_pairs(pairs(&[
            ("guild", "7"),
            ("bot", "zayden"),
            ("kind", "trivia"),
            ("body", "Capital of France?"),
            ("format", "open"),
            ("accepted", "Paris"),
            extra,
        ]))
    };

    assert_eq!(with(("choice_1", "a")), Err(EngagementError::PromptTrivia));
    assert_eq!(with(("answer", "1")), Err(EngagementError::PromptTrivia));
    assert_eq!(
        PromptForm::from_pairs(pairs(&[
            ("guild", "7"),
            ("bot", "zayden"),
            ("kind", "dare"),
            ("body", "Sing"),
            ("accepted", "x"),
        ])),
        Err(EngagementError::PromptTrivia)
    );
}

#[test]
fn prompt_form_rejects_a_bad_trivia_answer() {
    for answer in ["3", "0", "5", "x", ""] {
        assert_eq!(
            PromptForm::from_pairs(trivia_pairs(["a", "b", "", "d"], answer)),
            Err(EngagementError::PromptTrivia),
            "{answer:?}"
        );
    }
}

#[test]
fn prompt_form_rejects_choices_on_other_kinds() {
    assert_eq!(
        PromptForm::from_pairs(pairs(&[
            ("guild", "7"),
            ("bot", "zayden"),
            ("kind", "dare"),
            ("body", "Sing"),
            ("choice_1", "a"),
        ])),
        Err(EngagementError::PromptTrivia)
    );
}

#[test]
fn prompt_form_validates_the_id() {
    let with_id = |id: &str| {
        PromptForm::from_pairs(pairs(&[
            ("guild", "7"),
            ("bot", "zayden"),
            ("kind", "truth"),
            ("body", "x"),
            ("id", id),
        ]))
    };

    for bad in ["-1", "abc", "0"] {
        assert_eq!(
            with_id(bad),
            Err(EngagementError::Invalid("prompt id")),
            "{bad}"
        );
    }
    assert_eq!(with_id(" 12 ").unwrap().id, Some(12));
    assert_eq!(with_id("").unwrap().id, None);
}

#[test]
fn prompt_form_rejects_a_repeated_body_and_a_foreign_guild() {
    assert_eq!(
        PromptForm::from_pairs(pairs(&[
            ("guild", "7"),
            ("bot", "zayden"),
            ("kind", "truth"),
            ("body", "a"),
            ("body", "b"),
        ])),
        Err(EngagementError::DuplicateField("body".to_owned()))
    );

    let form = PromptForm::from_pairs(pairs(&[
        ("guild", "7"),
        ("bot", "zayden"),
        ("kind", "truth"),
        ("body", "a"),
    ]))
    .unwrap();
    assert_eq!(form.ensure_path_guild("7"), Ok(()));
    assert_eq!(form.ensure_path_guild("8"), Err(EngagementError::GuildMismatch));
}

#[test]
fn prompt_ref_form_needs_an_id() {
    assert_eq!(
        PromptRefForm::from_pairs(pairs(&[
            ("guild", "7"),
            ("bot", "zayden"),
            ("kind", "truth"),
        ])),
        Err(EngagementError::MissingField("id"))
    );
    assert_eq!(
        PromptRefForm::from_pairs(pairs(&[
            ("guild", "7"),
            ("bot", "zayden"),
            ("kind", "truth"),
            ("id", ""),
        ])),
        Err(EngagementError::Invalid("prompt id"))
    );
}

#[test]
fn party_view_falls_back_to_defaults() {
    let view = PartyView::parse(None);
    assert_eq!(view, PartyView {
        bot: Slot::Zayden,
        kind: PromptKind::Truth,
        page: 1,
        edit: None,
        trivia_period: Period::All,
        trivia_page: 0
    });

    for query in ["page=0", "page=abc", "page=-3", "kind=nope&bot=enzo&edit=zero"] {
        assert_eq!(PartyView::parse(Some(query)), view, "{query}");
    }
}

#[test]
fn party_view_href_only_carries_canonical_values() {
    let bare = format!("/guild/7/party?bot={}&kind=truth", Slot::Zayden.as_str());
    let garbage =
        PartyView::parse(Some("bot=%3Cscript%3E&kind=x%22&page=0&edit=-4"))
            .href("7");
    assert_eq!(garbage, bare);

    let view = PartyView::parse(Some("bot=maria&kind=trivia&page=3&edit=9"));
    assert_eq!(view.bot, Slot::Maria);
    assert_eq!(view.kind, PromptKind::Trivia);
    assert_eq!(
        view.href("7"),
        format!(
            "/guild/7/party?bot={}&kind=trivia&page=3&edit=9#prompt-editor",
            Slot::Maria.as_str()
        )
    );
}

#[test]
fn party_view_round_trips_the_trivia_board_keys() {
    let view = PartyView::parse(Some("bot=maria&kind=trivia&tp=week&tpage=2"));
    assert_eq!(view.trivia_period, Period::Week);
    assert_eq!(view.trivia_page, 2);
    assert_eq!(
        view.href("7"),
        format!(
            "/guild/7/party?bot={}&kind=trivia&tp=week&tpage=2",
            Slot::Maria.as_str()
        )
    );
}

#[test]
fn party_action_names_are_unique() {
    let names = party_actions();
    let unique: HashSet<_> = names.iter().collect();
    assert_eq!(unique.len(), names.len());
    assert_ne!(names.len(), 0);
}
