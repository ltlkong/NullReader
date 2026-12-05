-- Claim items, after `pool_items.lua` and a definition of `read(id)` (what
-- the claim replies of each item it claimed: the claimer's). No KEYS.
-- cfg: the pool (`pool`), how many at most (`max`), now (`now`), how many
-- open items are looked at a time (`window`) and the picker's tags
-- (`prefer`). A tagged item is claimed only by a picker that names its tag
-- (a warm route's step, by the instance that holds its warm state); an
-- untagged one by any. The picker's tagged items are taken first from the
-- `window` oldest, then the oldest untagged ones, `window` at a time.
-- Replies what `read(id)` makes of each claimed item.
local cfg = cjson.decode(ARGV[1])
local open, claimed = pool_key(cfg.pool, 'open'), pool_key(cfg.pool, 'claimed')
local tags = pool_key(cfg.pool, 'tags')
local max, window = cfg.max, cfg.window
local mine = {}
for _, tag in ipairs(cfg.prefer) do mine[tag] = true end
local picked = {}
local function tag_of(id) return redis.call('HGET', tags, id) end
if #cfg.prefer > 0 then
  for _, id in ipairs(redis.call('ZRANGE', open, 0, window - 1)) do
    if #picked >= max then break end
    local tag = tag_of(id)
    if tag and mine[tag] then picked[#picked + 1] = id end
  end
end
local from = 0
while #picked < max do
  local page = redis.call('ZRANGE', open, from, from + window - 1)
  if #page == 0 then break end
  for _, id in ipairs(page) do
    if #picked >= max then break end
    if not tag_of(id) then picked[#picked + 1] = id end
  end
  from = from + window
end
local out = {}
for _, id in ipairs(picked) do
  redis.call('ZREM', open, id)
  redis.call('ZADD', claimed, cfg.now, id)
  out[#out + 1] = read(id)
end
return out
