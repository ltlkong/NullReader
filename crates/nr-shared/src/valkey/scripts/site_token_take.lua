-- Give a new use of a rotating seed on a site the site's token it takes,
-- after `exit_address.lua`, `address_running.lua` and `site_token.lua`.
-- KEYS[1] = the site's tokens. cfg: what `site_token_standing` reads, a new
-- token (`fresh`) and when its window ends (`ends`, unix ms). The token that
-- stands (`site_token_standing`) when one does; else `fresh`, given now
-- beside the site's others, its field expiring at `ends`. Replies the token
-- taken and when it was given.
local cfg = cjson.decode(ARGV[1])
local token, given = site_token_standing(KEYS[1], cfg)
if token then return {token, given} end
local address = token_address(cfg.seed, cfg.fresh)
redis.call('HSET', KEYS[1], address, cfg.now)
redis.call('HPEXPIREAT', KEYS[1], cfg.ends, 'FIELDS', 1, address)
return {cfg.fresh, cfg.now}
