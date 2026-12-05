-- Give a lease back. KEYS[1] = the lease. cfg: the holder's token
-- (`holder`). Deleted only while it is the holder's. Replies 1 when it
-- was, else 0.
local cfg = cjson.decode(ARGV[1])
if redis.call('GET', KEYS[1]) == cfg.holder then
  return redis.call('DEL', KEYS[1])
end
return 0
