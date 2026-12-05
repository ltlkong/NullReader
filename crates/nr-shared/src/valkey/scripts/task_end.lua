-- Set a task to end, after `pool_items.lua`, `sched_add.lua`,
-- `seed_running.lua` and `task_common.lua`. KEYS[1] = its hash, KEYS[2] =
-- its cancel marker. cfg: the result (`result`), the marker's expiry, the task id, the task pool and the task's item there,
-- now, the counters as the planner read them (`read`, absent for a write
-- made whatever was read), and when its store is due with its entry
-- (`store`), the key of its request (`follow`, absent for a task that
-- holds none) and a closed crawl's or map's plan (`plan`, kept with the
-- result; absent for every other task). Once the task is gone, its item leaves the task pool and
-- nothing is written. When it has its result already, nothing is. When
-- `read` is no longer so, nothing is, as the planner's write of the plan
-- refuses (`task_planned.lua`). Otherwise the result is stored, the task
-- set to end (`$ENDING`), every step the task set in the pools that has not settled is
-- cancelled (`cancel_out`) and every parse with no record (`cancel_parses`),
-- its store is set in the timetable, the key of its request let go while
-- it names the task (`let_go`) and its item taken out of the task pool. Replies {-1, {}} when the task is gone, {-2, {}} when nothing was
-- written for `read`, else {1 when this call set it to end or 0, every
-- field of the task as a flat list}.
local cfg = cjson.decode(ARGV[1])
if redis.call('EXISTS', KEYS[1]) == 0 then
  remove_item(cfg.pool, cfg.id)
  return {-1, {}}
end
if redis.call('HEXISTS', KEYS[1], '$F_RESULT') == 1 then
  return {0, redis.call('HGETALL', KEYS[1])}
end
if cfg.read then
  if tonumber(redis.call('HGET', KEYS[1], '$F_PLANNED') or '0') ~= cfg.read.planned then
    return {-2, {}}
  end
  if tonumber(redis.call('HGET', KEYS[1], '$F_ENDS') or '0') ~= cfg.read.ends then
    remove_item(cfg.pool, cfg.id)
    offer_item(cfg.pool, cfg.id, '', cfg.at)
    return {-2, {}}
  end
end
redis.call('HSET', KEYS[1], '$F_RESULT', cfg.result, '$F_STATUS', '$ENDING')
if cfg.plan then
  redis.call('HSET', KEYS[1], '$F_PLAN', cfg.plan)
end
cancel_out(KEYS[1], KEYS[2], cfg.task_id, '', cfg.ttl_ms)
cancel_parses(KEYS[1], KEYS[2], cfg.task_id, cfg.ttl_ms)
due_add('$DUE_KEY', cfg.store.due, cfg.store.entry, false)
let_go(cfg.follow, cfg.id)
remove_item(cfg.pool, cfg.id)
return {1, redis.call('HGETALL', KEYS[1])}
