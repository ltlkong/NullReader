-- A seed is gone, after `session_common.lua`. KEYS[1] = its hash of the
-- sessions captured through it (each field `<origin>\t<storage key>`). No
-- cfg is read. Every session listed under it leaves its origin's hash
-- (`$SESSIONS_KEY<origin>`), with its proven mark, each published
-- (`discard_session`); the seed's hash goes. Replies how many left.
local gone = 0
for _, member in ipairs(redis.call('HKEYS', KEYS[1])) do
  local tab = string.find(member, '\t', 1, true)
  if tab then
    local origin, key = string.sub(member, 1, tab - 1), string.sub(member, tab + 1)
    local hash = '$SESSIONS_KEY' .. origin
    if redis.call('HEXISTS', hash, key) == 1 then
      discard_session(hash, key)
      gone = gone + 1
    end
  end
end
redis.call('DEL', KEYS[1])
return gone
