-- Take a timetable's entries due. KEYS[1] = the timetable. cfg: now
-- (`now`) and how many at most (`limit`). The entries due by now, the
-- earliest first, at most that many, leave the timetable. Replies them.
local cfg = cjson.decode(ARGV[1])
local due = redis.call('ZRANGEBYSCORE', KEYS[1], '-inf', cfg.now, 'LIMIT', 0, cfg.limit)
if #due > 0 then
  redis.call('ZREM', KEYS[1], unpack(due))
end
return due
