-- A background step (not a task) reported, after `pool_items.lua` and
-- `seed_running.lua`. KEYS[1] = where its record is kept, KEYS[2] = where
-- its job is kept. cfg: the record (`record`), how long it is kept
-- (`kept_ms`), the job id (`job_id`), the step's item and its pool. The
-- record is kept and announced for whoever set the step, and the item
-- leaves its pool with its job, the step no longer running through the
-- seed its job goes out through (`job_ended`), in one step. Replies 1.
local it = cjson.decode(ARGV[1])
redis.call('SET', KEYS[1], it.record, 'PX', it.kept_ms)
redis.call('PUBLISH', '$BACKGROUND_RESULTS', it.job_id)
job_ended(KEYS[2], it.item)
redis.call('DEL', KEYS[2])
remove_item(it.pool, it.item)
return 1
