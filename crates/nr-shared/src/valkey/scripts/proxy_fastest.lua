-- The fastest seeds. KEYS[1] = the ranking, KEYS[2] = the seeds' hash.
-- cfg: how many (`limit`, 0: every one). Replies the fastest seeds' JSON,
-- fastest first.
local cfg = cjson.decode(ARGV[1])
local ids = redis.call('ZRANGE', KEYS[1], 0, cfg.limit - 1)
if #ids == 0 then return {} end
return redis.call('HMGET', KEYS[2], unpack(ids))
