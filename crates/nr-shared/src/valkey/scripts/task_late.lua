-- A step is late, after `pool_items.lua` and `task_common.lua`. KEYS[1] =
-- the task's hash. cfg: the step (`step`) and the task's hand-back
-- (`hand`: the task pool, the task's item there and now). While the task exists, has
-- no result and no winner (whose win cancelled the step), the step has
-- not settled (no record, no failure) and no step of the task was told
-- late before, the step is recorded as the task's late one and the task
-- handed back (`hand_back`). Replies -1 when the task is gone, 1 when this
-- call recorded the step, else 0.
if redis.call('EXISTS', KEYS[1]) == 0 then return -1 end
if redis.call('HEXISTS', KEYS[1], '$F_RESULT') == 1 then return 0 end
if redis.call('HEXISTS', KEYS[1], '$F_WINNER') == 1 then return 0 end
local cfg = cjson.decode(ARGV[1])
if redis.call('HEXISTS', KEYS[1], '$F_ATTEMPT' .. cfg.step) == 1 then return 0 end
if redis.call('HEXISTS', KEYS[1], '$F_FAIL' .. cfg.step) == 1 then return 0 end
if redis.call('HSETNX', KEYS[1], '$F_LATE', cfg.step) == 0 then return 0 end
hand_back(KEYS[1], cfg.hand)
return 1
