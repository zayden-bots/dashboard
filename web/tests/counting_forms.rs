use counting::automation::{Action, Trigger};
use counting::settings::TimeoutRole;
use web::engagement::EngagementError;
use web::engagement::counting::{
    ceiling,
    parse_goal,
    parse_rule,
    parse_timeout,
    parse_top_n,
};

#[test]
fn a_goal_is_empty_or_a_positive_whole_number() {
    assert_eq!(parse_goal("  "), Ok(None));
    assert_eq!(parse_goal(" 1000 "), Ok(Some(1000)));
    for bad in ["0", "-5", "abc", "1.5"] {
        assert_eq!(parse_goal(bad), Err(EngagementError::CountingGoal));
    }
}

#[test]
fn rules_parse_into_a_trigger_and_an_action() {
    let parsed = parse_rule("each", "100", "pin", "", "", "", "").unwrap();
    assert_eq!(parsed.trigger, Trigger::Each(100));
    assert_eq!(parsed.action, Action::Pin);
    assert_eq!(parsed.role, None);

    let parsed = parse_rule("fail", "", "add_role", "123", "", "", "").unwrap();
    assert_eq!(parsed.trigger, Trigger::Fail);
    assert_eq!(parsed.action, Action::AddRole(123));
    assert_eq!(parsed.role, Some(123));

    let parsed = parse_rule("at", "69", "message", "", "  nice  ", "", "").unwrap();
    assert_eq!(parsed.action, Action::Message("nice".to_owned()));
}

#[test]
fn rules_refuse_what_they_cannot_run() {
    assert_eq!(
        parse_rule("each", "0", "pin", "", "", "", "").unwrap_err(),
        EngagementError::CountingRuleN
    );
    assert_eq!(
        parse_rule("each", "1000000001", "pin", "", "", "", "").unwrap_err(),
        EngagementError::CountingRuleN
    );
    assert_eq!(
        parse_rule("at", "x", "pin", "", "", "", "").unwrap_err(),
        EngagementError::CountingRuleN
    );
    assert_eq!(
        parse_rule("sometimes", "5", "pin", "", "", "", "").unwrap_err(),
        EngagementError::Invalid("trigger")
    );
    assert_eq!(
        parse_rule("at", "5", "dance", "", "", "", "").unwrap_err(),
        EngagementError::Invalid("action")
    );
    assert_eq!(
        parse_rule("at", "5", "unique_role", "", "", "", "").unwrap_err(),
        EngagementError::CountingRuleNeedsRole
    );
    assert_eq!(
        parse_rule("at", "5", "react", "", "   ", "", "").unwrap_err(),
        EngagementError::CountingRuleNeedsText
    );
    assert!(matches!(
        parse_rule("each", "1", "message", "", "hi", "", "").unwrap_err(),
        EngagementError::CountingRule(_)
    ));
}

#[test]
fn top_counts_are_one_to_twenty_five() {
    assert_eq!(parse_top_n("1"), Ok(1));
    assert_eq!(parse_top_n(" 25 "), Ok(25));
    for bad in ["0", "26", "", "x"] {
        assert_eq!(parse_top_n(bad), Err(EngagementError::CountingTopN));
    }
}

#[test]
fn timeouts_use_defaults_and_convert_minutes_to_seconds() {
    assert_eq!(
        parse_timeout("", "", "", 9),
        Ok(TimeoutRole { role_id: 9, fails: 3, window_secs: 86_400, secs: 3_600 })
    );
    assert_eq!(
        parse_timeout("50", "43200", "1", 9),
        Ok(TimeoutRole { role_id: 9, fails: 50, window_secs: 2_592_000, secs: 60 })
    );
    for (fails, window, minutes) in [
        ("0", "1", "1"),
        ("51", "1", "1"),
        ("1", "0", "1"),
        ("1", "43201", "1"),
        ("1", "1", "0"),
        ("1", "1", "43201"),
        ("x", "1", "1"),
    ] {
        assert_eq!(
            parse_timeout(fails, window, minutes, 9),
            Err(EngagementError::CountingTimeout)
        );
    }
}

#[test]
fn a_ceiling_is_the_highest_held_position_and_fails_closed() {
    let roles = [(1, 5), (2, 9), (3, 70_000)];
    assert_eq!(ceiling(&[1, 2], &roles), 9);
    assert_eq!(ceiling(&[], &roles), 0);
    assert_eq!(ceiling(&[7], &roles), 0);
    assert_eq!(ceiling(&[3, 1], &roles), 5);
}

#[test]
fn pattern_rules_parse_and_refuse_bad_patterns() {
    let parsed =
        parse_rule("regex", "", "add_role", "5", "", "(?i)nice", "").unwrap();
    assert_eq!(parsed.trigger.kind(), "regex");
    assert_eq!(parsed.trigger.n(), 0);
    assert_eq!(parsed.trigger.pattern(), Some("(?i)nice"));

    assert!(matches!(
        parse_rule("regex", "", "add_role", "5", "", "(", "").unwrap_err(),
        EngagementError::CountingRulePattern(_)
    ));
    assert!(matches!(
        parse_rule("regex", "", "add_role", "5", "", "  ", "").unwrap_err(),
        EngagementError::CountingRulePattern(_)
    ));
    assert!(matches!(
        parse_rule("regex", "", "message", "", "hi", "x", "").unwrap_err(),
        EngagementError::CountingRule(_)
    ));
}

#[test]
fn set_count_rules_need_a_target_from_zero_to_a_million() {
    let parsed = parse_rule("at", "1000", "set_count", "", "", "", " 0 ").unwrap();
    assert_eq!(parsed.action, Action::SetCount(0));

    for bad in ["", "x", "-1", "1000001", "1.5"] {
        assert_eq!(
            parse_rule("at", "1000", "set_count", "", "", "", bad).unwrap_err(),
            EngagementError::CountingRuleTarget
        );
    }
    assert!(matches!(
        parse_rule("fail", "", "set_count", "", "", "", "5").unwrap_err(),
        EngagementError::CountingRule(_)
    ));
}
