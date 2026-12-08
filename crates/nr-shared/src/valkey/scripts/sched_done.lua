-- An entry held by its run is done. KEYS[1] = the timetable. cfg: the
-- entry (`entry`) and until when it was held (`held_until`). It leaves the
-- timetable while it is still due then: one its run moved (a standing
-- entry set due again, one put back to run again) stays. Replies 1 if it
-- left, else 0.
local cfg = cjson.decode(ARGV[1])
local at = redis.call('ZSCORE', KEYS[1], cfg.entry)
if at and tonumber(at) == tonumber(cfg.held_until) then
  return redis.call('ZREM', KEYS[1], cfg.entry)
end
return 0
