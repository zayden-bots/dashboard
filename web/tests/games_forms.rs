use std::collections::HashSet;

use twilight_model::channel::ChannelType;
use web::app::guild::guild_id::engagement::{
    arcade_actions,
    counting_actions,
    discover_actions,
};
use web::auth::ChannelInfo;
use web::engagement::EngagementError;
use web::engagement::arcade::{PieRateForm, parse_rate};
use web::engagement::discover::{ChessForm, parse_hour};
use web::engagement::games::{
    ChannelForm,
    GuildForm,
    is_game_channel,
    parse_channel,
};

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

macro_rules! shape_test {
    ($test:ident, $form:ident, [$($key:literal),+]) => {
        #[test]
        fn $test() {
            let keys = [$($key),+];
            let valid: Vec<(&str, &str)> = keys.iter().map(|key| (*key, "7")).collect();
            let form = $form::from_pairs(pairs(&valid)).unwrap();
            assert_eq!(form.guild, "7");

            let mut reversed = valid.clone();
            reversed.reverse();
            assert!($form::from_pairs(pairs(&reversed)).is_ok());

            let mut unknown = valid.clone();
            unknown.push(("x", "1"));
            assert_eq!(
                $form::from_pairs(pairs(&unknown)),
                Err(EngagementError::UnknownField("x".to_owned()))
            );

            let mut bot = valid.clone();
            bot.push(("bot", "zayden"));
            assert_eq!(
                $form::from_pairs(pairs(&bot)),
                Err(EngagementError::UnknownField("bot".to_owned()))
            );

            let mut repeated = valid.clone();
            repeated.push(("guild", "7"));
            assert_eq!(
                $form::from_pairs(pairs(&repeated)),
                Err(EngagementError::DuplicateField("guild".to_owned()))
            );

            for missing in keys {
                let rest: Vec<(&str, &str)> =
                    valid.iter().copied().filter(|(key, _)| *key != missing).collect();
                assert_eq!(
                    $form::from_pairs(pairs(&rest)),
                    Err(EngagementError::MissingField(missing))
                );
            }

            assert_eq!(form.ensure_path_guild("8"), Err(EngagementError::GuildMismatch));
            assert_eq!(form.ensure_path_guild("7"), Ok(()));
        }
    };
}

shape_test!(guild_form_takes_exactly_its_keys, GuildForm, ["guild"]);
shape_test!(channel_form_takes_exactly_its_keys, ChannelForm, [
    "guild",
    "channel_id"
]);
shape_test!(pie_rate_form_takes_exactly_its_keys, PieRateForm, ["guild", "rate"]);
shape_test!(chess_form_takes_exactly_its_keys, ChessForm, [
    "guild",
    "channel_id",
    "hour"
]);

#[test]
fn parse_channel_accepts_only_usable_snowflakes() {
    assert_eq!(parse_channel("123"), Ok(123));
    assert_eq!(parse_channel(" 123 "), Ok(123));
    for bad in
        ["", "abc", "-5", "0", "18446744073709551615", "9223372036854775808", "1.5"]
    {
        assert_eq!(parse_channel(bad), Err(EngagementError::TextChannel), "{bad}");
    }
}

#[test]
fn parse_rate_is_a_whole_percentage() {
    assert_eq!(parse_rate("0"), Ok(0));
    assert_eq!(parse_rate("100"), Ok(100));
    assert_eq!(parse_rate(" 5 "), Ok(5));
    for bad in ["-1", "101", "", "5.5", "x"] {
        assert_eq!(parse_rate(bad), Err(EngagementError::PieRate), "{bad}");
    }
}

#[test]
fn parse_hour_is_a_utc_hour() {
    assert_eq!(parse_hour("0"), Ok(0));
    assert_eq!(parse_hour("23"), Ok(23));
    for bad in ["24", "-1", "", "noon"] {
        assert_eq!(parse_hour(bad), Err(EngagementError::ChessHour), "{bad}");
    }
}

#[test]
fn only_text_and_announcement_channels_are_game_channels() {
    let channel = |id: &str, kind| ChannelInfo {
        id: id.to_owned(),
        name: id.to_owned(),
        kind,
        tags: Vec::new(),
    };
    let channels = [
        channel("1", ChannelType::GuildText),
        channel("2", ChannelType::GuildAnnouncement),
        channel("3", ChannelType::GuildVoice),
        channel("4", ChannelType::GuildCategory),
        channel("5", ChannelType::GuildForum),
    ];

    assert!(is_game_channel(&channels, 1));
    assert!(is_game_channel(&channels, 2));
    assert!(!is_game_channel(&channels, 3));
    assert!(!is_game_channel(&channels, 4));
    assert!(!is_game_channel(&channels, 5));
    assert!(!is_game_channel(&channels, 6));
}

#[test]
fn action_names_are_distinct_path_segments() {
    assert_eq!(counting_actions(), [
        "add-channel",
        "remove-channel",
        "save-rules",
        "save-mode",
        "set-count",
        "save-fail-role",
        "add-bypass",
        "remove-bypass",
        "save-webhook",
        "save-cap",
        "save-goal",
        "save-unique-roles",
        "save-timeout-role",
        "add-automation",
        "remove-automation",
        "add-position-role",
        "remove-position-role",
        "save-liveboard",
        "add-filter",
        "remove-filter",
        "unlock-channel",
    ]);
    for names in [arcade_actions(), counting_actions(), discover_actions()] {
        assert_ne!(names.len(), 0);
        assert_eq!(names.iter().collect::<HashSet<_>>().len(), names.len());
        for name in names {
            assert!(
                name.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                "{name}"
            );
        }
    }
}
