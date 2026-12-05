-- A task's deadline fell due, after `pool_items.lua` and `task_common.lua`.
-- KEYS[1] = its hash. cfg: the task's hand-back (`hand`: the task pool,
-- the task's item there and now). Marks the deadline passed, once, counts
-- an end and, while the task has no result, sets it in the task pool
-- again, letting a planner's claim of it go (`offer_again`). Replies -1
-- when the task is gone, 1 when this call marked it, else 0.
if redis.call('EXISTS', KEYS[1]) == 0 then return -1 end
if redis.call('HSETNX', KEYS[1], '$F_DEADLINE', '1') == 0 then return 0 end
redis.call('HINCRBY', KEYS[1], '$F_ENDS', 1)
if redis.call('HEXISTS', KEYS[1], '$F_RESULT') == 0 then
  offer_again(cjson.decode(ARGV[1]).hand)
end
return 1
