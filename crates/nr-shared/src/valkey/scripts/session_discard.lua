-- Drop a session from the pool, after `session_common.lua`. KEYS[1] = its
-- origin's hash. cfg: its storage key (`storage_key`). The session leaves
-- with its proven mark, published (`discard_session`). Replies 1.
local cfg = cjson.decode(ARGV[1])
discard_session(KEYS[1], cfg.storage_key)
return 1
