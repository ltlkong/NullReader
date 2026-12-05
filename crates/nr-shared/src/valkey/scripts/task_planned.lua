-- The planner's write of the plan, after `pool_items.lua`, `sched_add.lua`,
-- `seed_running.lua` and `task_common.lua`. KEYS[1] = the task's hash.
-- cfg: the plan to store (`plan`), the task pool and the task's item
-- there, the counters as the planner read them (`read`: the plan's
-- writes and the task's ends), now, each use of a seed by the steps added
-- (`counters`, kept `counted_for_ms`; `seeds` last used now), and the
-- steps added (`set_step`: each with the seed it runs through). Once the
-- task is gone, its item leaves the task pool and nothing is written. When
-- it is set to end, or the plan was written since the planner read it,
-- nothing is, and the task's item is left as it is (the write that moved
-- the counter took the planner's claim out). When the task was handed back
-- since, nothing is, and its item is set in the task pool again (open),
-- for a planner to weigh what this one did not read. Otherwise the item
-- leaves the task pool, the plan is stored and the counter moves on, the
-- task is marked running when steps are added, and each is set in its
-- pool. Replies -1 when the task is gone, 0 when nothing was written, 1
-- when this call wrote the plan.
local cfg = cjson.decode(ARGV[1])
if redis.call('EXISTS', KEYS[1]) == 0 then
  remove_item(cfg.pool, cfg.id)
  return -1
end
if redis.call('HEXISTS', KEYS[1], '$F_RESULT') == 1 then return 0 end
if tonumber(redis.call('HGET', KEYS[1], '$F_PLANNED') or '0') ~= cfg.read.planned then return 0 end
if tonumber(redis.call('HGET', KEYS[1], '$F_ENDS') or '0') ~= cfg.read.ends then
  remove_item(cfg.pool, cfg.id)
  offer_item(cfg.pool, cfg.id, '', cfg.at)
  return 0
end
remove_item(cfg.pool, cfg.id)
redis.call('HSET', KEYS[1], '$F_PLAN', cfg.plan)
redis.call('HINCRBY', KEYS[1], '$F_PLANNED', 1)
if #cfg.steps > 0 then redis.call('HSET', KEYS[1], '$F_STATUS', '$RUNNING') end
for _, key in ipairs(cfg.counters) do
  redis.call('INCR', key)
  redis.call('PEXPIRE', key, cfg.counted_for_ms)
end
for _, seed in ipairs(cfg.seeds) do
  redis.call('HSET', '$LAST_USED', seed, cfg.at)
end
for _, it in ipairs(cfg.steps) do set_step(KEYS[1], it, cfg.at) end
return 1
