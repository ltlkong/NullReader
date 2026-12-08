-- Remove a seed everywhere, with its use time and its own marks, in one
-- step. KEYS[1] = the seeds' hash, KEYS[2] = the ranking, KEYS[3] = the
-- last uses, KEYS[4] = the seeds down, KEYS[5] = the marked origins,
-- KEYS[6] = the seeds held up, KEYS[7] = their marks' lengths. cfg:
-- the seed's id (`id`), the key of the group of its own (`group`) and the
-- prefixes of a site's hashes, each followed by the origin: of its
-- slowings (`slowed`) and their lengths (`slow_wait`), of its refusals
-- (`refused`) and their lengths (`refused_wait`), and of the groups left
-- out (`left_out`). The seed removed is said on `$HELD_SEEDS`, and each
-- mark removed on `$HELD_MARKS`; nothing is said of what was not there.
-- Replies 1 when the seed was stored, else 0.
local cfg = cjson.decode(ARGV[1])
local removed = redis.call('HDEL', KEYS[1], cfg.id)
redis.call('ZREM', KEYS[2], cfg.id)
redis.call('HDEL', KEYS[3], cfg.id)
if removed == 1 then
  redis.call('PUBLISH', '$HELD_SEEDS', cfg.id)
end
local function unmark(hash, field)
  if redis.call('HDEL', hash, field) == 1 then
    redis.call('PUBLISH', '$HELD_MARKS', hash .. '\t' .. field)
  end
end
unmark(KEYS[4], cfg.id)
unmark(KEYS[6], cfg.id)
redis.call('HDEL', KEYS[7], cfg.id)
for _, origin in ipairs(redis.call('ZRANGE', KEYS[5], 0, -1)) do
  unmark(cfg.slowed .. origin, cfg.id)
  redis.call('HDEL', cfg.slow_wait .. origin, cfg.id)
  unmark(cfg.refused .. origin, cfg.id)
  redis.call('HDEL', cfg.refused_wait .. origin, cfg.id)
  unmark(cfg.left_out .. origin, cfg.group)
end
return removed
