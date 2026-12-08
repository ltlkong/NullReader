-- Take a timetable's entries due, after `sched_add.lua`. KEYS[1] = the
-- timetable. cfg: now (`now`), how many at most (`limit`) and until when
-- each is held (`held_until`, '' for none). The entries due by now, the
-- earliest first, at most that many, are replied. Held, each moves to
-- `held_until` (said as an add is), to be taken again then unless its run
-- says done (`sched_done.lua`); else each leaves the timetable.
local cfg = cjson.decode(ARGV[1])
local due = redis.call('ZRANGEBYSCORE', KEYS[1], '-inf', cfg.now, 'LIMIT', 0, cfg.limit)
if #due > 0 then
  if cfg.held_until == '' then
    redis.call('ZREM', KEYS[1], unpack(due))
  else
    for _, entry in ipairs(due) do
      due_add(KEYS[1], cfg.held_until, entry, false)
    end
  end
end
return due
