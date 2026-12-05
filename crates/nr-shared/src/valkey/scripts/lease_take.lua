-- Take a lease. KEYS[1] = the lease, KEYS[2] = the names ever taken.
-- cfg: the holder's token (`holder`), how long it is held (`life_ms`) and
-- the lease's name (`name`). The name is recorded, then the lease taken
-- unless it is held. Replies 1 when it was taken, else 0.
local cfg = cjson.decode(ARGV[1])
redis.call('SADD', KEYS[2], cfg.name)
if redis.call('SET', KEYS[1], cfg.holder, 'NX', 'PX', cfg.life_ms) then
  return 1
end
return 0
