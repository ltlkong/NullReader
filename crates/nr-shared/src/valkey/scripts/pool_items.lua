-- What every script that sets, claims or takes out a pool's items shares.
-- A pool is named; its keys are those `crate::valkey::pool::PoolKeys`
-- names (`$POOL_KEY<name>:<part>`): open (sorted set: open ids by when
-- they were set), claimed (sorted set: claimed ids by when they were
-- claimed), tags (hash: id -> tag) and set (the channel that announces
-- what is set). An item is only its id and its tag: its work is its
-- owner's.

-- The key (or channel) `part` of pool `pool`.
local function pool_key(pool, part)
  return '$POOL_KEY' .. pool .. ':' .. part
end

-- Set item `id` open in pool `pool` at `at` and announce it, unless the id
-- is there already (open or claimed). Returns 1 when it set it.
local function offer_item(pool, id, tag, at)
  local open, claimed = pool_key(pool, 'open'), pool_key(pool, 'claimed')
  if redis.call('ZSCORE', open, id) or redis.call('ZSCORE', claimed, id) then return 0 end
  if tag and tag ~= '' then redis.call('HSET', pool_key(pool, 'tags'), id, tag) end
  redis.call('ZADD', open, at, id)
  redis.call('PUBLISH', pool_key(pool, 'set'), '1')
  return 1
end

-- Take item `id` out of pool `pool`, open or claimed.
local function remove_item(pool, id)
  redis.call('ZREM', pool_key(pool, 'open'), id)
  redis.call('ZREM', pool_key(pool, 'claimed'), id)
  redis.call('HDEL', pool_key(pool, 'tags'), id)
end

-- Where item `id` of pool `pool` stands: 'claimed', 'open' or 'absent'.
local function item_state(pool, id)
  if redis.call('ZSCORE', pool_key(pool, 'claimed'), id) then return 'claimed' end
  if redis.call('ZSCORE', pool_key(pool, 'open'), id) then return 'open' end
  return 'absent'
end
