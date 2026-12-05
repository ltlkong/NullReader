-- Give up a parse that has no record, at its parse lease's end, after
-- `pool_items.lua` and `task_common.lua`. KEYS[1] = the task's hash,
-- KEYS[2] = its cancel marker. cfg: what `give_up` takes, its
-- record field as `kept`, and its spec's field (`spec`). A parse the task
-- did not set, one with its record, or one of a task with its result, is
-- left; otherwise it is given up (`give_up`). Replies where the item stood
-- when this call gave the parse up, else ''.
if redis.call('EXISTS', KEYS[1]) == 0 then return '' end
local cfg = cjson.decode(ARGV[1])
if redis.call('HEXISTS', KEYS[1], cfg.spec) == 0
  or redis.call('HEXISTS', KEYS[1], cfg.kept) == 1
  or redis.call('HEXISTS', KEYS[1], '$F_RESULT') == 1 then
  return ''
end
return give_up(KEYS[1], KEYS[2], cfg)
