-- What every script that adds to a timetable shares (`crate::sched`): a
-- timetable is a sorted set (entry by due time), and its runners follow
-- its channel, its key and `$TIMETABLE_ADDED`.

-- Add `entry` at `at` to the timetable `key` (with `nx`, only when it is
-- not there; else an entry there moves to `at`), and publish `at` on the
-- timetable's channel when the entry is the earliest now: a runner sleeps
-- until the earliest entry, so one behind it wakes no one. Returns ZADD's
-- reply.
local function due_add(key, at, entry, nx)
  local first = redis.call('ZRANGE', key, 0, 0, 'WITHSCORES')
  local added
  if nx then
    added = redis.call('ZADD', key, 'NX', at, entry)
  else
    added = redis.call('ZADD', key, at, entry)
  end
  if (not nx or added == 1) and (#first == 0 or tonumber(at) < tonumber(first[2])) then
    redis.call('PUBLISH', key .. '$TIMETABLE_ADDED', at)
  end
  return added
end
