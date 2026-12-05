-- What the scripts that drop a session from the session pool share
-- (`crate::sessions`): an origin's sessions are a hash
-- (`$SESSIONS_KEY<origin>`), each session a field under its storage key,
-- its proven mark a field of its own beside it (its storage key and
-- `$PROVEN`); every change is published on `$HELD_SESSIONS`.

-- Drop the session stored under `storage_key` from its origin's hash
-- `key`, with its proven mark, and publish it; nothing when the hash does
-- not hold it.
local function discard_session(key, storage_key)
  if redis.call('HDEL', key, storage_key) == 1 then
    redis.call('HDEL', key, storage_key .. '$PROVEN')
    redis.call('PUBLISH', '$HELD_SESSIONS',
      'del\t' .. string.sub(key, #'$SESSIONS_KEY' + 1) .. '\t' .. storage_key)
  end
end
