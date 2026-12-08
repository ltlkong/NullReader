-- Forget a seed's marks that double on a site and their doubling, each
-- unless it was set after the step that passed started. KEYS = each
-- mark's two hashes, in pairs, as `proxy_mark_doubling.lua`'s KEYS[1..2].
-- cfg: the seed (`seed`) and the step's start (`started_at`, ms). A mark
-- forgotten is published on `$HELD_MARKS`. Replies 0 when a mark was kept
-- so, else 1. What is kept is `proxy_pool::outlives_pass`'s rule, which the
-- in-memory store calls.
local cfg = cjson.decode(ARGV[1])
local kept = 0
for i = 1, #KEYS, 2 do
  local until_ms = tonumber(redis.call('HGET', KEYS[i], cfg.seed))
  local last = tonumber(redis.call('HGET', KEYS[i + 1], cfg.seed))
  if until_ms and last and until_ms - last > tonumber(cfg.started_at) then
    kept = 1
  else
    if redis.call('HDEL', KEYS[i], cfg.seed) == 1 then
      redis.call('PUBLISH', '$HELD_MARKS', KEYS[i] .. '\t' .. cfg.seed)
    end
    redis.call('HDEL', KEYS[i + 1], cfg.seed)
  end
end
return 1 - kept
