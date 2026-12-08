-- A background step (not a task) reported, after `pool_items.lua`,
-- `exit_address.lua`, `address_running.lua` and `site_token.lua`. KEYS[1] = where its record is
-- kept, KEYS[2] = where its job is kept, KEYS[3] = when its end drops the
-- site token it went out with, the site's tokens. cfg: the record
-- (`record`), how long it is kept (`kept_ms`), the job id (`job_id`), the
-- step's item and its pool, and the token to drop (`drop`: the address
-- the step went out through). The record is kept and announced for whoever
-- set the step, the item leaves its pool with its job, the step no longer
-- running through the address its job goes out through (`job_ended`), and
-- the token alone leaves the site's tokens, in one step. Replies 1.
local it = cjson.decode(ARGV[1])
redis.call('SET', KEYS[1], it.record, 'PX', it.kept_ms)
redis.call('PUBLISH', '$BACKGROUND_RESULTS', it.job_id)
job_ended(KEYS[2], it.item)
redis.call('DEL', KEYS[2])
remove_item(it.pool, it.item)
if type(it.drop) == 'string' then drop_site_token(KEYS[3], it.drop) end
return 1
