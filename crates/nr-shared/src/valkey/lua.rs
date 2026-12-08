//! Every Valkey script the storage layer runs, built one way.

use std::sync::LazyLock;

use redis::{Script, ScriptInvocation};

use super::keys;
use super::sessions::PROVEN;
use crate::learning::{Of, VENDOR_FIELD};
use crate::model::LiveState;
use crate::tasks::{SYNC_TIMETABLE, TIMETABLE, fields};
use crate::templates::VERSION_FIELD;

/// The Lua that sets an item open in a pool and takes one out.
pub(crate) const POOL_ITEMS: &str = include_str!("scripts/pool_items.lua");
/// A claim of a pool's items, after a definition of `read(id)`.
pub(crate) const POOL_CLAIM: &str = include_str!("scripts/pool_claim.lua");
/// The Lua that adds an entry to a timetable (`due_add`).
pub(crate) const SCHED_ADD: &str = include_str!("scripts/sched_add.lua");
/// The Lua of an exit's address as the store keys it (`token_address`, `exit_address`,
/// `token_of`).
pub(crate) const EXIT_ADDRESS: &str = include_str!("scripts/exit_address.lua");
/// The Lua of the steps running through each exit's address (`running_add`, `running_remove`,
/// `running_count`, `job_ended`), after [`EXIT_ADDRESS`].
pub(crate) const ADDRESS_RUNNING: &str = include_str!("scripts/address_running.lua");
/// The Lua of the site's tokens of the rotating seeds (`site_token_standing`, `drop_site_token`),
/// after [`EXIT_ADDRESS`] and [`ADDRESS_RUNNING`].
pub(crate) const SITE_TOKEN: &str = include_str!("scripts/site_token.lua");
/// The Lua that drops a session from its origin's pool (`discard_session`).
pub(crate) const SESSION_COMMON: &str = include_str!("scripts/session_common.lua");
/// The Lua every write of a task shares, after [`POOL_ITEMS`], [`SCHED_ADD`] and
/// [`ADDRESS_RUNNING`].
pub(crate) const TASK_COMMON: &str = include_str!("scripts/task_common.lua");

/// The script of the Lua `parts`, in order ([`source`]).
pub(crate) fn script(parts: &[&str]) -> Script {
    Script::new(&source(parts))
}

/// A call of `script` with `keys` and `cfg`, its one argument.
pub(crate) fn call<'a>(
    script: &'a Script,
    keys: &[String],
    cfg: &serde_json::Value,
) -> ScriptInvocation<'a> {
    let mut call = script.prepare_invoke();
    for key in keys {
        call.key(key);
    }
    call.arg(cfg.to_string());
    call
}

/// Each name a script may write, with what is put in for it.
pub(crate) static NAMES: LazyLock<Vec<(&'static str, String)>> = LazyLock::new(|| {
    let mut names = vec![
        // The key space.
        ("$TASK_KEY", keys::TASK_PREFIX.to_string()),
        ("$MARKER_SUFFIX", keys::CANCEL_SUFFIX.to_string()),
        ("$BACKGROUND_JOB", keys::BACKGROUND_JOB_PREFIX.to_string()),
        ("$POOL_KEY", keys::POOL_PREFIX.to_string()),
        ("$DUE_KEY", keys::timetable(TIMETABLE)),
        ("$SYNC_KEY", keys::timetable(SYNC_TIMETABLE)),
        ("$LAST_USED", keys::PROXY_LAST_USED.to_string()),
        ("$ADDRESS_RUNNING", keys::PROXY_RUNNING.to_string()),
        ("$SESSIONS_KEY", keys::sessions("")),
        // An anti-bot vendor's learned rows, its name to follow.
        ("$LEARN_VENDOR", keys::learning(&Of::Vendor(String::new()))),
        ("$VENDOR_FIELD", VENDOR_FIELD.to_string()),
        // In a Lua string: a tab, which no storage key holds.
        ("$PROVEN", PROVEN.replace('\t', "\\t")),
        ("$TEMPLATE_VERSION", VERSION_FIELD.to_string()),
        // The channels.
        ("$CANCEL_CHANNEL", keys::CH_CANCEL.to_string()),
        ("$ENDED_CHANNEL", keys::CH_TASK_ENDED.to_string()),
        (
            "$BACKGROUND_RESULTS",
            keys::CH_BACKGROUND_RESULTS.to_string(),
        ),
        ("$DONE_CHANNEL", keys::ch_done("")),
        ("$TIMETABLE_ADDED", keys::TIMETABLE_ADDED.to_string()),
        ("$HELD_SESSIONS", keys::CH_HELD_SESSIONS.to_string()),
        ("$HELD_TEMPLATES", keys::CH_HELD_TEMPLATES.to_string()),
        ("$HELD_MARKS", keys::CH_HELD_MARKS.to_string()),
        ("$HELD_SEEDS", keys::CH_HELD_SEEDS.to_string()),
        ("$HELD_LEARNING", keys::CH_HELD_LEARNING.to_string()),
        ("$SEED_CHANNEL", keys::CH_SEED.to_string()),
        // The task's fields.
        ("$F_SPEC", fields::SPEC.to_string()),
        ("$F_PLAN", fields::PLAN.to_string()),
        ("$F_RESULT", fields::RESULT.to_string()),
        ("$F_STATUS", fields::STATUS.to_string()),
        ("$F_WINNER", fields::WINNER.to_string()),
        ("$F_PLANNED", fields::PLANNED.to_string()),
        ("$F_ENDS", fields::ENDS.to_string()),
        ("$F_DEADLINE", fields::DEADLINE.to_string()),
        ("$F_ITEM", fields::ITEM.to_string()),
        ("$F_FAIL", fields::FAIL.to_string()),
        ("$F_TRAFFIC", fields::TRAFFIC.to_string()),
        ("$F_LATE", fields::LATE.to_string()),
        ("$F_ATTEMPT", fields::ATTEMPT.to_string()),
        ("$F_PARSE_ITEM", fields::PARSE_ITEM.to_string()),
        ("$F_PARSED", fields::PARSED.to_string()),
        ("$F_PARSE", fields::PARSE.to_string()),
        ("$F_PARENT_STATE", fields::PARENT_STATE.to_string()),
        ("$F_CHILDREN_ENDED", fields::CHILDREN_ENDED.to_string()),
        ("$F_CHILD_END", fields::CHILD_END.to_string()),
        // The task's states.
        ("$TODO", LiveState::Todo.as_str().to_string()),
        ("$RUNNING", LiveState::Running.as_str().to_string()),
        ("$ENDING", LiveState::Ending.as_str().to_string()),
    ];
    names.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    names
});

/// The Lua `parts`, joined in order, with each name of [`NAMES`] put in.
pub(crate) fn source(parts: &[&str]) -> String {
    NAMES
        .iter()
        .fold(parts.join("\n"), |source, (name, value)| {
            source.replace(name, value)
        })
}

#[cfg(test)]
#[path = "../../tests/unit/valkey/lua.rs"]
mod tests;
