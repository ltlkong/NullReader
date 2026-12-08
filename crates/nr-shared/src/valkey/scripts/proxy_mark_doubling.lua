-- Set a mark that doubles (a slowing, a refusal, a seed held up) on a seed
-- on a site, or on every site.
-- KEYS[1] = the site's hash of the mark, KEYS[2] = its hash of the marks'
-- last lengths, KEYS[3] = the marked origins, KEYS[4] = the seeds. cfg: the
-- seed (`seed`), the length the site said (`said`, -1: none), the first
-- and the longest length (`first`, `most`), how long past its end its
-- length is remembered (`remembered`), now (`now`, ms), the site's origin
-- (`origin`, '': every site, its hashes no site's) and the kind of seed the mark is never set on (`never_on`, '':
-- none).
-- The mark is published on `$HELD_MARKS`. Replies the length set, 0 when
-- the seed was marked already or is of that kind as stored. The length is
-- `proxy_pool::doubled_ms`'s rule, which the in-memory store calls.
local cfg = cjson.decode(ARGV[1])
if cfg.never_on ~= '' then
  local seed = redis.call('HGET', KEYS[4], cfg.seed)
  if seed and cjson.decode(seed).kind == cfg.never_on then return 0 end
end
if redis.call('HEXISTS', KEYS[1], cfg.seed) == 1 then return 0 end
local last = tonumber(redis.call('HGET', KEYS[2], cfg.seed))
local most = tonumber(cfg.most)
local ms = tonumber(cfg.said)
if ms < 0 then
  if last then ms = math.min(most, last * 2) else ms = tonumber(cfg.first) end
else
  ms = math.min(most, ms)
end
ms = math.max(1, math.floor(ms))
local now = tonumber(cfg.now)
redis.call('HSETEX', KEYS[1], 'PX', ms, 'FIELDS', 1, cfg.seed, now + ms)
redis.call('PUBLISH', '$HELD_MARKS', KEYS[1] .. '\t' .. cfg.seed .. '\t' .. (now + ms))
redis.call('HSETEX', KEYS[2], 'PX', ms + tonumber(cfg.remembered), 'FIELDS', 1, cfg.seed, ms)
if cfg.origin ~= '' then
  redis.call('ZADD', KEYS[3], 'GT', now + ms + tonumber(cfg.remembered), cfg.origin)
end
redis.call('ZREMRANGEBYSCORE', KEYS[3], '-inf', now)
return ms
