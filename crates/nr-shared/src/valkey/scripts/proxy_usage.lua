-- How the address a new use of each seed on a site takes is used
-- (`crate::proxy_pool::ProxyStore::usage`), after `exit_address.lua`,
-- `address_running.lua` and `site_token.lua`. KEYS[1] = the site's tokens.
-- cfg: the seeds (`seeds`: each its id `id`, its window `window` when it
-- rotates, and its group's counter `group` when the operator named the
-- group), what the counter of an address's uses against the site this
-- window starts with (`uses_on`), the limits (`site_limit`,
-- `running_limit`) and now (`now`). A seed's address is its own; a rotating
-- seed's the site's token a use would take now (`site_token_standing`), a
-- new one, unused, when none stands. Replies per seed, in order: its
-- address's uses against the site this window, its group's, the steps
-- running through its address, and when the seed was last used (-1:
-- never).
local cfg = cjson.decode(ARGV[1])
local replies = {}
for _, seed in ipairs(cfg.seeds) do
  local address = seed.id
  if type(seed.window) == 'string' then
    local token = site_token_standing(KEYS[1], {
      seed = seed.id, window = seed.window, needs = cfg.now, avoid = {},
      site_limit = cfg.site_limit, running_limit = cfg.running_limit,
      uses_on = cfg.uses_on, now = cfg.now,
    })
    address = token and token_address(seed.id, token)
  end
  local used, running = 0, 0
  if address then
    used = tonumber(redis.call('GET', cfg.uses_on .. address) or '0')
    running = running_count(address, cfg.now)
  end
  local group_used = used
  if type(seed.group) == 'string' then
    group_used = tonumber(redis.call('GET', seed.group) or '0')
  end
  local last = redis.call('HGET', '$LAST_USED', seed.id) or '-1'
  replies[#replies + 1] = {used, group_used, running, last}
end
return replies
