-- Every healthy seed. KEYS[1] = the ranking, KEYS[2] = the seeds' hash.
-- Replies their JSON, fastest first.
local ids = redis.call('ZRANGE', KEYS[1], 0, -1)
if #ids == 0 then return {} end
return redis.call('HMGET', KEYS[2], unpack(ids))
