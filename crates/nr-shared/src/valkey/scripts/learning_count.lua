-- Count what one step showed. KEYS: the hash of each level counted at, in
-- order, then the origin's vendor's (`Of::VendorOf`). cfg: how many days a
-- count is kept (`kept_days`), the day counted, by the writer's clock
-- (`day`), the ms from now until `kept_days` after that day began
-- (`gone_in_ms`), the vendor named on the page (`vendor`, '' none), each
-- level's counts, in the order of its key (`levels`: each a list of counts,
-- each its row, counter and by how much, `row`, `counter`, `by`), and the
-- counts at the site's vendor (`at_vendor`). Each field `<row> <day>
-- <counter>` is added to and removed `gone_in_ms` from now. A vendor named
-- becomes the origin's for `kept_days`; the counts at the site's vendor go
-- to the one named, else to the origin's as it stands, else nowhere. What
-- was written is published on `$HELD_LEARNING` in one message, a line each
-- (`<hash>\t<field>\t<value>`), each field with its total after the count,
-- so a line heard twice changes nothing. Replies 1.
local cfg = cjson.decode(ARGV[1])
local day = cfg.day
local kept = cfg.kept_days
local said = {}
local vendor_of = KEYS[#KEYS]
local vendor = cfg.vendor
if vendor ~= '' then
  redis.call('HSET', vendor_of, '$VENDOR_FIELD', vendor)
  redis.call('EXPIRE', vendor_of, kept * 86400)
  said[#said + 1] = vendor_of .. '\t$VENDOR_FIELD\t' .. vendor
else
  vendor = redis.call('HGET', vendor_of, '$VENDOR_FIELD') or ''
end
local function count(key, counts)
  for _, c in ipairs(counts) do
    local field = c.row .. ' ' .. day .. ' ' .. c.counter
    local total = redis.call('HINCRBY', key, field, c.by)
    redis.call('HPEXPIRE', key, cfg.gone_in_ms, 'FIELDS', 1, field)
    said[#said + 1] = key .. '\t' .. field .. '\t' .. total
  end
end
for i, counts in ipairs(cfg.levels) do
  count(KEYS[i], counts)
end
if vendor ~= '' then
  count('$LEARN_VENDOR' .. vendor, cfg.at_vendor)
end
if #said > 0 then
  redis.call('PUBLISH', '$HELD_LEARNING', table.concat(said, '\n'))
end
return 1
