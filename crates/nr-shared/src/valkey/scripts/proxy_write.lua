-- Write a seed's state, keep the healthy ranking in step with it and say
-- so on `$HELD_SEEDS`, in one step, so its followers hear the writes in
-- the order they were made. KEYS[1] = the seeds' hash, KEYS[2] = the
-- ranking. cfg: the seed's id (`id`), its state's JSON (`state`), the
-- speed it is ranked by (`speed`, '': not ranked) and, for a state made
-- from one read (`was`), that state's JSON as read: then it is written
-- only while the seed is stored so. Replies 1 when written, 0 when the
-- seed was written or deleted since it was read.
local cfg = cjson.decode(ARGV[1])
if cfg.was and redis.call('HGET', KEYS[1], cfg.id) ~= cfg.was then
  return 0
end
redis.call('HSET', KEYS[1], cfg.id, cfg.state)
if cfg.speed == '' then
  redis.call('ZREM', KEYS[2], cfg.id)
else
  redis.call('ZADD', KEYS[2], cfg.speed, cfg.id)
end
redis.call('PUBLISH', '$HELD_SEEDS', cfg.id .. '\t' .. cfg.state)
return 1
