-- Add a session to the pool. KEYS[1] = its seed's hash, KEYS[2] = its
-- origin's hash. cfg: its storage key (`storage_key`), its JSON
-- (`session`), when it ends (`until`, unix ms), the storage key it
-- replaces (`replaces`, '' none) and its origin (`origin`). The replaced
-- session leaves, with its proven mark; this one is set with its expiry,
-- and listed under its seed until then; both published on
-- `$HELD_SESSIONS`. Replies 1.
local cfg = cjson.decode(ARGV[1])
if cfg.replaces ~= '' and redis.call('HDEL', KEYS[2], cfg.replaces) == 1 then
  redis.call('HDEL', KEYS[2], cfg.replaces .. '$PROVEN')
  redis.call('PUBLISH', '$HELD_SESSIONS', 'del\t' .. cfg.origin .. '\t' .. cfg.replaces)
end
redis.call('HSETEX', KEYS[2], 'PXAT', cfg['until'], 'FIELDS', 1, cfg.storage_key, cfg.session)
redis.call('HSETEX', KEYS[1], 'PXAT', cfg['until'], 'FIELDS', 1,
  cfg.origin .. '\t' .. cfg.storage_key, '')
redis.call('PUBLISH', '$HELD_SESSIONS', 'add\t' .. cfg.origin .. '\t' .. cfg.session)
return 1
