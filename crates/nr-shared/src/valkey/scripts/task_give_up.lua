-- Give up a step that has not settled, at its scrape lease's end, after
-- `pool_items.lua`, `sched_add.lua`, `address_running.lua` and
-- `task_common.lua`. KEYS[1] = the task's hash, KEYS[2] = its cancel
-- marker. cfg: what `give_up` takes, its failure field as
-- `kept`, and the step's record field (`attempt`). A step already settled
-- (reported, given up), of a task won (the winner, or a step the win
-- cancelled) or of a task with its result is left. Otherwise the step no
-- longer runs through its address (`step_ended`) and it is given up
-- (`give_up`). Replies where the item stood when this call gave the step
-- up, else ''.
if redis.call('EXISTS', KEYS[1]) == 0 then return '' end
local cfg = cjson.decode(ARGV[1])
if redis.call('HEXISTS', KEYS[1], cfg.attempt) == 1
  or redis.call('HEXISTS', KEYS[1], cfg.kept) == 1
  or redis.call('HEXISTS', KEYS[1], '$F_WINNER') == 1
  or redis.call('HEXISTS', KEYS[1], '$F_RESULT') == 1 then
  return ''
end
step_ended(KEYS[1], tostring(cfg.step))
return give_up(KEYS[1], KEYS[2], cfg)
