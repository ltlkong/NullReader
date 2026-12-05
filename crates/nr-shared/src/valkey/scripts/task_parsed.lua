-- A parse's parser reported, after `pool_items.lua` and `task_common.lua`.
-- KEYS[1] = the task's hash. cfg: its record (`record`), its item and its
-- pool, its lease's entry in the timetable, its spec's and its record's
-- fields (`spec_field`, `record_field`), and the task's hand-back
-- (`hand_back`). Its item
-- leaves its pool and its lease the timetable. While the task exists and
-- set the parse, its record is kept unless it has one (first report
-- wins), and the task handed back when it is. Replies -1 when the task is
-- gone, 1 when this call kept the record, else 0.
local cfg = cjson.decode(ARGV[1])
remove_item(cfg.pool, cfg.item)
redis.call('ZREM', '$DUE_KEY', cfg.entry)
if redis.call('EXISTS', KEYS[1]) == 0 then return -1 end
if redis.call('HEXISTS', KEYS[1], cfg.spec_field) == 0 then return 0 end
if redis.call('HSETNX', KEYS[1], cfg.record_field, cfg.record) == 0 then return 0 end
hand_back(KEYS[1], cfg.hand)
return 1
