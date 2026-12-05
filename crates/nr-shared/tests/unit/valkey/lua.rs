use super::*;

/// A name that begins another never takes part of it.
#[test]
fn each_name_is_put_in_whole() {
    assert_eq!(
        source(&[
            "'$F_PLAN' '$F_PLANNED'",
            "'$F_PARSE' '$F_PARSED' '$F_PARSE_ITEM'",
            "'$RUNNING' '$SEED_RUNNING'",
            "'$DUE_KEY' .. '$TIMETABLE_ADDED'",
        ]),
        format!(
            "'{}' '{}'\n'{}' '{}' '{}'\n'{}' '{}'\n'{}' .. '{}'",
            fields::PLAN,
            fields::PLANNED,
            fields::PARSE,
            fields::PARSED,
            fields::PARSE_ITEM,
            LiveState::Running.as_str(),
            keys::proxy_running(""),
            keys::timetable(TIMETABLE),
            keys::TIMETABLE_ADDED,
        )
    );
}

/// A timetable's channel is its key and what the scripts add to it.
#[test]
fn a_timetables_channel_is_its_key_and_the_suffix() {
    assert_eq!(
        format!("{}{}", keys::timetable(TIMETABLE), keys::TIMETABLE_ADDED),
        keys::timetable_added(TIMETABLE)
    );
}

/// A session's proven mark is written in a Lua string as its tab.
#[test]
fn the_proven_mark_is_a_lua_string() {
    assert_eq!(source(&["'$PROVEN'"]), "'\\tproven'");
}
