-- Count what one step showed. KEYS: the hash of each level counted at, in
-- order, then the origin's vendor's when `vendor` names one. cfg: how
-- many days a count is kept (`kept_days`), the vendor named on the page
-- (`vendor`, '' none) and each level's counts, in the order of its key
-- (`levels`: each a list of counts, each its row, counter and by how much,
-- `row`, `counter`, `by`). The day is Valkey's own (`TIME`); each field
-- `<row> <day> <counter>` is added to and removed `kept_days` after its
-- day began, the vendor becomes the origin's for as long, and what was
-- written is published on `$HELD_LEARNING` in one message, a line each
-- (`<hash>\t<field>\t<value>`). Replies 1.
local cfg = cjson.decode(ARGV[1])
local now = redis.call('TIME')
local day = math.floor(tonumber(now[1]) / 86400)
local kept = cfg.kept_days
local gone_at = (day + kept) * 86400
local said = {}
if cfg.vendor ~= '' then
  local key = KEYS[#KEYS]
  redis.call('HSET', key, 'vendor', cfg.vendor)
  redis.call('EXPIRE', key, kept * 86400)
  said[#said + 1] = key .. '\tvendor\t' .. cfg.vendor
end
for i, counts in ipairs(cfg.levels) do
  for _, c in ipairs(counts) do
    local field = c.row .. ' ' .. day .. ' ' .. c.counter
    redis.call('HINCRBY', KEYS[i], field, c.by)
    redis.call('HEXPIREAT', KEYS[i], gone_at, 'FIELDS', 1, field)
    said[#said + 1] = KEYS[i] .. '\t' .. field .. '\t' .. c.by
  end
end
if #said > 0 then
  redis.call('PUBLISH', '$HELD_LEARNING', table.concat(said, '\n'))
end
return 1
