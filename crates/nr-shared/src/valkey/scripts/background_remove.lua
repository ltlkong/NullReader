-- Take a background step (not a task) out, after `pool_items.lua`,
-- `exit_address.lua` and `address_running.lua`. KEYS[1] = where its job is kept. cfg: the step's
-- item and its pool. The item leaves its pool with its job, the step no
-- longer running through the address its job goes out through
-- (`job_ended`),
-- in one step. Replies 1.
local it = cjson.decode(ARGV[1])
job_ended(KEYS[1], it.item)
redis.call('DEL', KEYS[1])
remove_item(it.pool, it.item)
return 1
