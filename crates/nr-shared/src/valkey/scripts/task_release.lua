-- A planner that has nothing to write lets the task go, after
-- `pool_items.lua`, `sched_add.lua`, `address_running.lua` and
-- `task_common.lua`: the task waits for what runs (a win's parses, a
-- parse task's parses). KEYS[1] = the task's hash. cfg: the task pool and
-- the task's item there, the counters as the planner read them (`read`:
-- the plan's writes and the task's ends) and now (`at`). Checked as the
-- planner's write of the plan is (`task_planned.lua`): once the task is
-- gone, its item leaves the task pool; when it is set to end, or its plan
-- was written since the planner read it, its item is left as it is (the
-- write that did so took the planner's claim out); when it was handed back
-- since, its item is set in the task pool again (open), for a planner to
-- weigh what this one did not read. Otherwise its item leaves the task
-- pool. Nothing of the task is written. Replies -1 when the task is gone,
-- 0 when the item was left or set again, 1 when this call took it out.
local cfg = cjson.decode(ARGV[1])
if redis.call('EXISTS', KEYS[1]) == 0 then
  remove_item(cfg.pool, cfg.id)
  return -1
end
if redis.call('HEXISTS', KEYS[1], '$F_RESULT') == 1 then return 0 end
local moved = moved_since(KEYS[1], cfg.read)
if moved == 'handed_back' then offer_again(cfg) end
if moved then return 0 end
remove_item(cfg.pool, cfg.id)
return 1
