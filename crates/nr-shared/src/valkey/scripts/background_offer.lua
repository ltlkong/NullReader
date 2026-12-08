-- Set a background step (not a task), after `pool_items.lua`,
-- `exit_address.lua` and `address_running.lua`. KEYS[1] = where its job is kept. cfg: the job
-- (`job`), how long it is kept (`kept_ms`), the step's item and its pool,
-- when it is set, the exit's address it goes out through ('' none), its
-- lease end
-- and now. The job is kept for the claim to read, the item set open,
-- untagged, and the step counted as running through its address
-- (`running_add`), in one step, unless the item is there. Replies 1 when
-- it set it.
local cfg = cjson.decode(ARGV[1])
if offer_item(cfg.pool, cfg.item, '', cfg.at) == 0 then return 0 end
redis.call('SET', KEYS[1], cfg.job, 'PX', cfg.kept_ms)
running_add(cfg.address, cfg.item, cfg.lease_end, cfg.now)
return 1
