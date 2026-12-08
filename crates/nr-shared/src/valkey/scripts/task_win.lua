-- A step delivered its whole share, after `pool_items.lua`,
-- `sched_add.lua`, `address_running.lua`, `session_common.lua` and
-- `task_common.lua`. KEYS[1] = the task's hash, KEYS[2] = its cancel
-- marker, KEYS[3] = the site's origin's hash in the session pool when the
-- step left its session dead. cfg: the step (`step`), its record
-- (`record`), the task id, the step's item and its pool, the marker's
-- expiry, the step's own record and failure fields, the traffic it
-- reported, the task's hand-back (`hand_back`), the parses to set if it
-- wins (`parses`: each its parser, its spec, its pool and item, and its
-- step) and the dead session's storage key (`dead`, '' none). The step's
-- item leaves its pool, and the step no longer runs through its address
-- (`step_ended`). Keeps the record (first report wins), with the first
-- adding its traffic to the task's and dropping the dead session from the
-- session pool (`discard_session`); claims the win (first success wins,
-- never for a step that failed or was given up, nor once the task has its
-- result); the winner cancels every other step the task set in the pools
-- that has not settled and takes their items out of their pools, no
-- longer running through their addresses (`cancel_out`), sets each parse
-- (kept in the task, recorded with it for the end to cancel, its item set
-- in its pool), and hands the task back. Replies nil when the task is
-- gone, else {first, won}.
local cfg = cjson.decode(ARGV[1])
remove_item(cfg.pool, cfg.item)
if redis.call('EXISTS', KEYS[1]) == 0 then return false end
step_ended(KEYS[1], cfg.step)
local first = redis.call('HSETNX', KEYS[1], cfg.attempt, cfg.record)
if first == 1 and cfg.traffic > 0 then
  redis.call('HINCRBY', KEYS[1], '$F_TRAFFIC', cfg.traffic)
end
if first == 1 and cfg.dead ~= '' then
  discard_session(KEYS[3], cfg.dead)
end
local won = 0
if redis.call('HEXISTS', KEYS[1], cfg.failed) == 1
  or redis.call('HEXISTS', KEYS[1], '$F_RESULT') == 1 then
  won = 0
elseif redis.call('HSETNX', KEYS[1], '$F_WINNER', cfg.step) == 1 then
  won = 1
  cancel_out(KEYS[1], KEYS[2], cfg.task_id, cfg.step, cfg.ttl_ms)
  for _, p in ipairs(cfg.parses) do set_parse(KEYS[1], p, cfg.hand.at) end
  hand_back(KEYS[1], cfg.hand)
elseif redis.call('HGET', KEYS[1], '$F_WINNER') == cfg.step then
  won = 1
end
return {first, won}
