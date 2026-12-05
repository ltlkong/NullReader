-- Renew a lease. KEYS[1] = the lease. cfg: the holder's token (`holder`)
-- and how long it is held from now (`life_ms`). Extended only while it is
-- the holder's. Replies 1 when it was, else 0.
local cfg = cjson.decode(ARGV[1])
if redis.call('GET', KEYS[1]) == cfg.holder then
  return redis.call('PEXPIRE', KEYS[1], cfg.life_ms)
end
return 0
