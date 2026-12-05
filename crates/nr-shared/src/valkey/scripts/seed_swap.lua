-- Swap a kind's seed sets. KEYS[1] = the kind's version stamp, KEYS[2] =
-- its hash of sets, KEYS[3] = its order. cfg: the stamp the writer read
-- (`read_at`, '' for none), the new stamp (`version`), what is published
-- (`said`), the order (`order`, '' to leave it), the sets written
-- (`write`: each its name and the set as stored) and the names dropped
-- (`drop`). Only when the stamp is still the one read: the order is
-- stored, the sets written and the names dropped, the stamp set to the
-- new one and `said` published on `$SEED_CHANNEL`. Replies 1, or 0 when
-- the stamp was another (nothing written).
local cfg = cjson.decode(ARGV[1])
local was = redis.call('GET', KEYS[1]) or ''
if was ~= cfg.read_at then return 0 end
if cfg.order ~= '' then
  redis.call('SET', KEYS[3], cfg.order)
end
for _, set in ipairs(cfg.write) do
  redis.call('HSET', KEYS[2], set[1], set[2])
end
for _, name in ipairs(cfg.drop) do
  redis.call('HDEL', KEYS[2], name)
end
redis.call('SET', KEYS[1], cfg.version)
redis.call('PUBLISH', '$SEED_CHANNEL', cfg.said)
return 1
