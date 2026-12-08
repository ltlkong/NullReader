-- What every script that sets or ends a step, or reads an address's use,
-- shares of the steps running through each exit's address
-- (`crate::valkey::keys::proxy_running`), after `exit_address.lua`: a
-- sorted set per address (`$ADDRESS_RUNNING<address>`) of the steps'
-- items, each scored by its step's lease end. A step out directly has no
-- address ('') and counts nowhere.

-- Count step `item` as running through `address` from `now` until it ends,
-- or until `lease_end` when nothing ends it; the steps whose lease ended by
-- `now` leave, and the set is kept until the latest lease end in it.
local function running_add(address, item, lease_end, now)
  if type(address) ~= 'string' or address == '' then return end
  local key = '$ADDRESS_RUNNING' .. address
  redis.call('ZREMRANGEBYSCORE', key, '-inf', now)
  redis.call('ZADD', key, lease_end, item)
  local left = tonumber(lease_end) - tonumber(now)
  if left > 0 and redis.call('PTTL', key) < left then
    redis.call('PEXPIRE', key, left)
  end
end

-- Step `item` ended: it no longer runs through `address`.
local function running_remove(address, item)
  if type(address) ~= 'string' or address == '' then return end
  redis.call('ZREM', '$ADDRESS_RUNNING' .. address, item)
end

-- How many steps run through `address` at `now`: those whose lease is not
-- over.
local function running_count(address, now)
  return redis.call('ZCOUNT', '$ADDRESS_RUNNING' .. address, '(' .. now, '+inf')
end

-- The background step whose job is kept at `job_key` (its item `item`)
-- ended: it no longer runs through the address its job goes out through
-- (`ScrapeJob::proxy`). Nothing once the job is gone: what removed it
-- ended the step.
local function job_ended(job_key, item)
  local job = redis.call('GET', job_key)
  if not job then return end
  local proxy = cjson.decode(job).proxy
  if type(proxy) == 'table' then running_remove(exit_address(proxy), item) end
end
