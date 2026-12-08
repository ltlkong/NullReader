-- What every script that takes, reads or drops the site's tokens of the
-- rotating seeds shares (`crate::valkey::keys::site_tokens`), after
-- `exit_address.lua` and `address_running.lua`: a hash per site, a field
-- per token, its address (`token_address`), its value when it was given
-- (unix ms), each field expiring with the token's window.

-- The site's token of a rotating seed a use takes, of the site's kept at
-- `key`, and when it was given (as stored). `c`: the seed (`seed`), its
-- window (`window`, ms), until when the use needs it (`needs`, unix ms),
-- the addresses it must avoid (`avoid`), the limits (`site_limit`,
-- `running_limit`), what the counter of an address's uses against the
-- site this window starts with (`uses_on`), and now (`now`). Of the seed's
-- tokens whose window, from their giving, lasts past `needs` and that are
-- none of `avoid`, the one given first (the least token of those given
-- at once) that is under both limits as its own address: used fewer than
-- `site_limit` times against the site this window, and fewer than
-- `running_limit` steps running through it. Nil when none is.
local function site_token_standing(key, c)
  local avoid = {}
  for _, address in ipairs(c.avoid) do avoid[address] = true end
  local best, best_at, best_given
  local fields = redis.call('HGETALL', key)
  for i = 1, #fields, 2 do
    local address, given = fields[i], fields[i + 1]
    local token = token_of(address, c.seed)
    local at = tonumber(given)
    if token and not avoid[address]
        and at + tonumber(c.window) > tonumber(c.needs)
        and (not best_at or at < best_at or (at == best_at and token < best)) then
      local used = tonumber(redis.call('GET', c.uses_on .. address) or '0')
      if used < tonumber(c.site_limit)
          and running_count(address, c.now) < tonumber(c.running_limit) then
        best, best_at, best_given = token, at, given
      end
    end
  end
  return best, best_given
end

-- Drop the site's token whose address is `address` from the site's tokens
-- kept at `key`, the site's others staying. Returns 1 when it was the
-- site's, else 0.
local function drop_site_token(key, address)
  return redis.call('HDEL', key, address)
end
