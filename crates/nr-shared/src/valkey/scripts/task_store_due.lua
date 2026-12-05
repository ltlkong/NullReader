-- The store of a task set to end fell due, after `pool_items.lua`,
-- `sched_add.lua` and `task_common.lua`. KEYS[1] = its hash. cfg: the
-- task's hand-back (`hand`: the task pool, the task's item there and
-- now) and when its store is next due with its entry (`store`). Only while
-- the task is live with its result: the planner that set it to end did not
-- store it (it died, or could not write it), so an end is counted, the
-- task set in the task pool again, that planner's claim let go
-- (`offer_again`), and its store set again. Replies 1 when it did, else 0.
if redis.call('HEXISTS', KEYS[1], '$F_RESULT') == 0 then return 0 end
local cfg = cjson.decode(ARGV[1])
redis.call('HINCRBY', KEYS[1], '$F_ENDS', 1)
offer_again(cfg.hand)
due_add('$DUE_KEY', cfg.store.due, cfg.store.entry, false)
return 1
