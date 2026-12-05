-- A step delivered its whole share, after `pool_items.lua`,
-- `sched_add.lua`, `seed_running.lua` and `task_common.lua`. KEYS[1] = the
-- task's hash, KEYS[2] = its cancel marker. cfg: the step (`step`), its
-- record (`record`), the task id, the step's item and its pool,
-- the marker's expiry, the step's own record and failure fields, the
-- traffic it reported, the task's hand-back (`hand_back`) and the parses
-- to set if it wins (`parses`: each its parser, its spec, its pool and
-- item, its lease end and the lease's entry). The step's item leaves its
-- pool, and the step no longer runs through its seed (`step_ended`). Keeps
-- the record (first report wins), with the first adding its traffic to
-- the task's; claims the win (first success wins, never for a step that
-- failed or was given up, nor once the task has its result); the winner
-- cancels every other step the task set in the pools that has not settled
-- and takes their items out of their pools, no longer running through
-- their seeds (`cancel_out`), sets each parse (kept in the task, recorded
-- with it for the end to cancel, its item set in its pool, its lease in
-- the timetable), and hands the task back. Replies nil when the task is
-- gone, else {first, won}.
local cfg = cjson.decode(ARGV[1])
remove_item(cfg.pool, cfg.item)
if redis.call('EXISTS', KEYS[1]) == 0 then return false end
step_ended(KEYS[1], cfg.step)
local first = redis.call('HSETNX', KEYS[1], cfg.attempt, cfg.record)
if first == 1 and cfg.traffic > 0 then
  redis.call('HINCRBY', KEYS[1], '$F_TRAFFIC', cfg.traffic)
end
local won = 0
if redis.call('HEXISTS', KEYS[1], cfg.failed) == 1
  or redis.call('HEXISTS', KEYS[1], '$F_RESULT') == 1 then
  won = 0
elseif redis.call('HSETNX', KEYS[1], '$F_WINNER', cfg.step) == 1 then
  won = 1
  cancel_out(KEYS[1], KEYS[2], cfg.task_id, cfg.step, cfg.ttl_ms)
  for _, p in ipairs(cfg.parses) do
    redis.call('HSET', KEYS[1], '$F_PARSE' .. p.parser, p.spec)
    redis.call('HSET', KEYS[1], '$F_PARSE_ITEM' .. p.parser,
      cjson.encode({pool = p.pool, item = p.id, step = p.step, entry = p.entry}))
    offer_item(p.pool, p.id, '', cfg.hand.at)
    due_add('$DUE_KEY', p.lease_end, p.entry, false)
  end
  hand_back(KEYS[1], cfg.hand)
elseif redis.call('HGET', KEYS[1], '$F_WINNER') == cfg.step then
  won = 1
end
return {first, won}
