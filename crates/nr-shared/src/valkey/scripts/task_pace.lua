-- A crawl's pace fell due, after `pool_items.lua` and `task_common.lua`.
-- KEYS[1] = its hash. cfg: the task's hand-back (`hand`: the task pool,
-- the task's item there and now). While the crawl has no result, counts
-- an end and sets it in the task pool again, letting a planner's claim of
-- it go (`offer_again`), for a planner's turn to make the child its pace
-- held back. Replies -1 when the task is gone, 1 when this call handed it
-- back, else 0.
if redis.call('EXISTS', KEYS[1]) == 0 then return -1 end
if redis.call('HEXISTS', KEYS[1], '$F_RESULT') == 1 then return 0 end
redis.call('HINCRBY', KEYS[1], '$F_ENDS', 1)
offer_again(cjson.decode(ARGV[1]).hand)
return 1
