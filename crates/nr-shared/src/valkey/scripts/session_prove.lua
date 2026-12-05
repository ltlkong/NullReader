-- Mark a session as proven. KEYS[1] = its origin's hash. cfg: its storage
-- key (`storage_key`) and its origin (`origin`). If the hash holds the
-- session and it is not marked yet, its mark, a field of its own beside
-- it, is set to end when the session does, and published on
-- `$HELD_SESSIONS`. Replies 1 when it was marked, else 0.
local cfg = cjson.decode(ARGV[1])
local mark = cfg.storage_key .. '$PROVEN'
if redis.call('HEXISTS', KEYS[1], cfg.storage_key) == 0 or redis.call('HEXISTS', KEYS[1], mark) == 1 then
  return 0
end
local ends = redis.call('HPEXPIRETIME', KEYS[1], 'FIELDS', 1, cfg.storage_key)[1]
redis.call('HSETEX', KEYS[1], 'PXAT', ends, 'FIELDS', 1, mark, '1')
redis.call('PUBLISH', '$HELD_SESSIONS', 'proven\t' .. cfg.origin .. '\t' .. cfg.storage_key)
return 1
