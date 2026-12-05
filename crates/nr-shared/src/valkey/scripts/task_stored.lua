-- A task set to end is in Postgres, after `pool_items.lua`,
-- `sched_add.lua`, `seed_running.lua` and `task_common.lua`. KEYS[1] = its
-- hash, KEYS[2] = its cancel marker, KEYS[3] = its parent's hash, for a
-- crawl's or a map's child. cfg: the answer to the caller waiting on it
-- (`answer`, absent when none: the planner instance that holds the call,
-- `to`, whose channel is `$DONE_CHANNEL<to>`, and the answer, `result`),
-- the task's end as announced (`ended`, absent for a follower, whose end
-- is not announced), the task pool and the task's item there, whether the
-- caller read the task live (`live`), now (`at`), its entry in the remote
-- sync's timetable with when it is due (`sync`), for a child its end as
-- its parent reads it (`child_end`: the parent's id, the end, its
-- traffic), for a leader each of its followers' results (`followers`:
-- each its id, its result and when its store is due with its entry) and
-- the address its page replied at (`replied`, absent when none), and its
-- entries in the tasks' timetable (`dues`). Its item leaves the task pool
-- and its entries the tasks' timetable. A task read live that is gone was
-- stored by another: nothing more. Otherwise, in that order: the caller is
-- answered; a leader sets each follower that is live and not set to end
-- to end with its result and the address its page replied at, its store
-- in the timetable, and offers it in the task pool, a planner's claim of
-- it let go (`offer_again`), for a planner to write and store it; the
-- task's live data and its cancel marker are removed; a child's end is
-- recorded in its parent while the parent is live and not set to end
-- (numbered in the order the ends came, its traffic added to the
-- parent's) and the parent handed back, and a parent set to end, as one
-- stored and wiped, records nothing; its entry is added to the remote
-- sync's timetable and its end is announced. From then on Postgres is the
-- only place the task exists. Replies 1 when it answered and announced,
-- else 0.
local it = cjson.decode(ARGV[1])
remove_item(it.pool, it.id)
for _, entry in ipairs(it.dues) do redis.call('ZREM', '$DUE_KEY', entry) end
if it.live and redis.call('EXISTS', KEYS[1]) == 0 then return 0 end
if it.answer then redis.call('PUBLISH', '$DONE_CHANNEL' .. it.answer.to, it.answer.result) end
for _, f in ipairs(it.followers) do
  local follower = '$TASK_KEY' .. f.id
  if redis.call('EXISTS', follower) == 1 and redis.call('HEXISTS', follower, '$F_RESULT') == 0 then
    redis.call('HSET', follower, '$F_RESULT', f.result, '$F_STATUS', '$ENDING')
    if it.replied then redis.call('HSET', follower, '$F_REPLIED', it.replied) end
    due_add('$DUE_KEY', f.store.due, f.store.entry, false)
    offer_again({pool = it.pool, id = f.id, at = it.at})
  end
end
redis.call('UNLINK', KEYS[1], KEYS[2])
if it.child_end and redis.call('EXISTS', KEYS[3]) == 1
    and redis.call('HEXISTS', KEYS[3], '$F_RESULT') == 0 then
  local n = redis.call('HINCRBY', KEYS[3], '$F_CHILDREN_ENDED', 1)
  redis.call('HSET', KEYS[3], '$F_CHILD_END' .. n, it.child_end['end'])
  redis.call('HINCRBY', KEYS[3], '$F_TRAFFIC', it.child_end.traffic)
  hand_back(KEYS[3], {pool = it.pool, id = it.child_end.parent, at = it.at})
end
due_add('$SYNC_KEY', it.sync.due, it.sync.entry, false)
if it.ended then redis.call('PUBLISH', '$ENDED_CHANNEL', it.ended) end
return 1
