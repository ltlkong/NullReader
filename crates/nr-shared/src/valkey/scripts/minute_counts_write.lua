-- Write counts by minute (`crate::stores::MinuteCountStore::write`).
-- KEYS[1] = the name's counts, a hash of unix minute -> count. cfg: the
-- minutes counted (`cells`, each [minute, count] as text), the oldest
-- minute kept (`oldest`) and how long the counts are kept after this write
-- (`keep_ms`). The cells are set, every minute held older than the oldest
-- kept is dropped, whenever it was written, and the counts are kept for
-- `keep_ms`. Replies how many minutes are held.
local cfg = cjson.decode(ARGV[1])
for _, cell in ipairs(cfg.cells) do
  redis.call('HSET', KEYS[1], cell[1], cell[2])
end
local oldest = tonumber(cfg.oldest)
for _, minute in ipairs(redis.call('HKEYS', KEYS[1])) do
  if tonumber(minute) < oldest then
    redis.call('HDEL', KEYS[1], minute)
  end
end
redis.call('PEXPIRE', KEYS[1], cfg.keep_ms)
return redis.call('HLEN', KEYS[1])
