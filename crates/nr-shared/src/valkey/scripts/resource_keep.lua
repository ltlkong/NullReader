-- Keep a resource's head (`crate::resources::ResourceHeadStore::keep`).
-- KEYS[1] = the entry's head, KEYS[2] = the body's marker. cfg: what the
-- context brought (`kept`: the head but its contexts, as its JSON text),
-- its digest (`digest`), the context that brought it (`context`), how
-- many contexts are kept at most (`most`), how long the head is kept
-- (`head_ms`), the body's storage key (`body`, '' when the body was not
-- just stored) and how long the marker is kept (`marker_ms`). The head is
-- stored as JSON built here: its digest, what was brought as given (never
-- read again, so its numbers stay as written) and the contexts that
-- brought it (`brought_by`). The contexts that brought the same digest
-- stay and this one is added, up to the most; another digest counts from
-- this context. A head stored that is not one is an error. Replies how
-- many contexts brought it.
local cfg = cjson.decode(ARGV[1])
local brought = {}
local before = redis.call('GET', KEYS[1])
if before then
  local head = cjson.decode(before)
  if type(head) ~= 'table' or type(head.digest) ~= 'string'
    or type(head.brought_by) ~= 'table' then
    return redis.error_reply('the head kept at ' .. KEYS[1] .. ' is no head')
  end
  if head.digest == cfg.digest then
    for _, context in ipairs(head.brought_by) do
      if type(context) ~= 'string' then
        return redis.error_reply('the head kept at ' .. KEYS[1] .. ' names a context that is no text')
      end
      brought[#brought + 1] = context
    end
  end
end
local known = false
for _, context in ipairs(brought) do
  if context == cfg.context then known = true end
end
if not known and #brought < cfg.most then brought[#brought + 1] = cfg.context end
redis.call('SET', KEYS[1],
  cjson.encode({digest = cfg.digest, kept = cfg.kept, brought_by = brought}),
  'PX', cfg.head_ms)
if cfg.body ~= '' then
  redis.call('SET', KEYS[2], cfg.body, 'PX', cfg.marker_ms)
end
return #brought
