-- A parent's turn (a crawl's, a map's, a search's or a batch's), the
-- planner's write of it, after `pool_items.lua`, `sched_add.lua`,
-- `address_running.lua` and `task_common.lua`. KEYS[1] = the parent's hash.
-- cfg: its plan (`plan`), its state (`state`), the task pool and the
-- parent's item there, the counters as the planner read them (`read`), how
-- many of its children's ends the planner read (`heard`: the first that
-- many, in the order they came), now (`at`), the children made
-- (`children`: each its hash, its spec, how long it is kept and as
-- `make_task` takes it) and, for a crawl its robots.txt's `Crawl-delay`
-- paces, when its next child is due with its pace's entry in the tasks'
-- timetable (`pace`, absent when none). Once the parent is gone, its item
-- leaves the task pool and nothing is written; when it is set to end, or
-- its plan was written since the planner read it, nothing is, and its item
-- is left as it is (the write that did so took the planner's claim out).
-- Otherwise its item leaves the task pool, its plan and the state are
-- stored, the counter moves on and it is marked running; the ends of its
-- children the planner read are taken out (heard), those that came since
-- stay; each child is made live (`make_task`), and the pace's entry is set
-- (moved when it is there: one a crawl). When the parent was handed back
-- since the planner read it (a child's end among what hands it back), its
-- item is set in the task pool again (open), for a planner to weigh what
-- this one did not read. Replies -1 when the parent is gone, 0 when
-- nothing was written, 1 when this call wrote the turn.
local cfg = cjson.decode(ARGV[1])
if redis.call('EXISTS', KEYS[1]) == 0 then
  remove_item(cfg.pool, cfg.id)
  return -1
end
if redis.call('HEXISTS', KEYS[1], '$F_RESULT') == 1 then return 0 end
local moved = moved_since(KEYS[1], cfg.read)
if moved == 'planned' then return 0 end
remove_item(cfg.pool, cfg.id)
redis.call('HSET', KEYS[1], '$F_PLAN', cfg.plan, '$F_PARENT_STATE', cfg.state, '$F_STATUS', '$RUNNING')
redis.call('HINCRBY', KEYS[1], '$F_PLANNED', 1)
local ended = {}
for _, name in ipairs(redis.call('HKEYS', KEYS[1])) do
  if string.sub(name, 1, #'$F_CHILD_END') == '$F_CHILD_END' then
    ended[#ended + 1] = {n = tonumber(string.sub(name, #'$F_CHILD_END' + 1)), name = name}
  end
end
table.sort(ended, function(a, b) return a.n < b.n end)
for i = 1, math.min(cfg.heard, #ended) do
  redis.call('HDEL', KEYS[1], ended[i].name)
end
for _, c in ipairs(cfg.children) do
  make_task(c.key, c.spec, c.kept_ms, c.make)
end
if cfg.pace then
  due_add('$DUE_KEY', cfg.pace.due, cfg.pace.entry, false)
end
if moved == 'handed_back' then offer_item(cfg.pool, cfg.id, '', cfg.at) end
return 1
