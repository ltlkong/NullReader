-- Forget a group left out on a site: a step through one of its seeds got a
-- reply from the site. KEYS[1] = the site's hash of groups left out. cfg:
-- the group (`group`). A mark forgotten is published on `$HELD_MARKS`.
-- Replies 1 when the group was left out there, else 0.
local cfg = cjson.decode(ARGV[1])
if redis.call('HDEL', KEYS[1], cfg.group) == 1 then
  redis.call('PUBLISH', '$HELD_MARKS', KEYS[1] .. '\t' .. cfg.group)
  return 1
end
return 0
