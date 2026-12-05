-- What every script that sets or ends a step shares of the steps running
-- through each seed (`crate::valkey::keys::proxy_running`): a sorted set
-- per seed (`$SEED_RUNNING<seed>`) of the steps' items, each scored by its
-- step's lease end. A step out directly has no seed ('') and counts
-- nowhere.

-- Count step `item` as running through `seed` from `now` until it ends, or
-- until `lease_end` when nothing ends it; the steps whose lease ended by
-- `now` leave, and the set is kept until the latest lease end in it.
local function running_add(seed, item, lease_end, now)
  if type(seed) ~= 'string' or seed == '' then return end
  local key = '$SEED_RUNNING' .. seed
  redis.call('ZREMRANGEBYSCORE', key, '-inf', now)
  redis.call('ZADD', key, lease_end, item)
  local left = tonumber(lease_end) - tonumber(now)
  if left > 0 and redis.call('PTTL', key) < left then
    redis.call('PEXPIRE', key, left)
  end
end

-- Step `item` ended: it no longer runs through `seed`.
local function running_remove(seed, item)
  if type(seed) ~= 'string' or seed == '' then return end
  redis.call('ZREM', '$SEED_RUNNING' .. seed, item)
end

-- The background step whose job is kept at `job_key` (its item `item`)
-- ended: it no longer runs through the seed its job goes out through
-- (`ScrapeJob::proxy`). Nothing once the job is gone: what removed it
-- ended the step.
local function job_ended(job_key, item)
  local job = redis.call('GET', job_key)
  if not job then return end
  local proxy = cjson.decode(job).proxy
  if type(proxy) == 'table' then running_remove(proxy.id, item) end
end
