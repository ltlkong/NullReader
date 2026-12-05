-- A parent's turn (a crawl's, a map's or a search's), the planner's
-- write of it, after `pool_items.lua`, `sched_add.lua`, `seed_running.lua` and
-- `task_common.lua`. KEYS[1] = the parent's hash. cfg: its plan (`plan`),
-- its state (`state`), the task pool and the parent's item
-- there, the counters as the planner read them (`read`),
-- now (`at`), the children made (`children`: each its hash, its spec,
-- how long it is kept and as `make_task` takes it) and, for a crawl its
-- robots.txt's `Crawl-delay` paces, when its next child is due with its
-- pace's entry in the tasks' timetable (`pace`, absent when none).
-- Checked as the planner's write of the plan is (`task_planned.lua`): once
-- the parent is gone, its item leaves the task pool and nothing is
-- written; when it is set to end, or its plan was written since the
-- planner read it, nothing is, and its item is left as it is; when it was
-- handed back since (a child's end among what hands it back), nothing is,
-- and its item is set in the task pool again (open). Otherwise its item
-- leaves the task pool, its plan and the state are stored, the counter
-- moves on and it is marked running; the ends of its children it holds
-- are taken out (heard: none came since the planner read them, or the
-- write would be refused), each child is made live (`make_task`: a
-- follower of the open task that holds its request's key, if one does),
-- and the pace's entry is set (moved when it is there: one a crawl).
-- Replies -1 when the parent is gone, 0 when nothing was written, 1 when
-- this call wrote the turn.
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
redis.call('HSET', KEYS[1], '$F_PLAN', cfg.plan, '$F_PARENT_STATE', cfg.state, '$F_STATUS', '$RUNNING')
redis.call('HINCRBY', KEYS[1], '$F_PLANNED', 1)
for _, name in ipairs(redis.call('HKEYS', KEYS[1])) do
  if string.sub(name, 1, #'$F_CHILD_END') == '$F_CHILD_END' then
    redis.call('HDEL', KEYS[1], name)
  end
end
for _, c in ipairs(cfg.children) do
  make_task(c.key, c.spec, c.kept_ms, c.make)
end
if cfg.pace then
  due_add('$DUE_KEY', cfg.pace.due, cfg.pace.entry, false)
end
return 1
