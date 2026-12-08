-- A step failed, after `pool_items.lua`, `sched_add.lua`,
-- `address_running.lua`, `session_common.lua` and `task_common.lua`. KEYS[1]
-- = the task's hash, KEYS[2] = the site's origin's hash in the session
-- pool when the step left its session dead. cfg: its record field
-- (`attempt`) and the record (`record`), its failure field (`failed`)
-- and the failure (`failure`), the dead session's storage key (`dead`, ''
-- none), the step, its item and its pool, the traffic it reported and the
-- task's hand-back (`hand_back`). The step's item leaves its pool, and the step no longer
-- runs through its address (`step_ended`). Keeps both (first report wins);
-- the failure first recorded hands the task back; with the first report,
-- the step's traffic is added to the task's and the dead session leaves
-- the session pool (`discard_session`, as the pool's own discard drops
-- it). Replies nil when the task is gone, else 1 for the step's first
-- report, 0 for another.
local it = cjson.decode(ARGV[1])
remove_item(it.pool, it.item)
if redis.call('EXISTS', KEYS[1]) == 0 then return false end
step_ended(KEYS[1], it.step)
local first = redis.call('HSETNX', KEYS[1], it.attempt, it.record)
if redis.call('HSETNX', KEYS[1], it.failed, it.failure) == 1 then
  hand_back(KEYS[1], it.hand)
end
if first == 1 and it.traffic > 0 then
  redis.call('HINCRBY', KEYS[1], '$F_TRAFFIC', it.traffic)
end
if first == 1 and it.dead ~= '' then
  discard_session(KEYS[2], it.dead)
end
return first
