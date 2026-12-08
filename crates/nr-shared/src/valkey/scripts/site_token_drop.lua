-- Drop a site's token of a rotating seed alone, after `exit_address.lua`,
-- `address_running.lua` and `site_token.lua`: a step through it ended on a
-- row of the ends table that changes its address. KEYS[1] = the site's
-- tokens. cfg: the address the step went out through (`address`). Replies 1
-- when it was the site's, else 0; the site's others stay.
local cfg = cjson.decode(ARGV[1])
return drop_site_token(KEYS[1], cfg.address)
