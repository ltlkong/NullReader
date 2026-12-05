-- Complete an item, after `pool_items.lua`. No KEYS. cfg: the pool
-- (`pool`) and the item (`id`). Takes the item out of its pool, open or
-- claimed. Replies 1.
local cfg = cjson.decode(ARGV[1])
remove_item(cfg.pool, cfg.id)
return 1
