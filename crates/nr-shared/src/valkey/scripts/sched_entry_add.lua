-- Add an entry to a timetable, after `sched_add.lua`. KEYS[1] = the
-- timetable. cfg: when it is due (`at`), the entry (`entry`) and whether
-- it is added only when it is not there (`missing`). Replies 1 if it was
-- added, else 0 (`due_add`).
local cfg = cjson.decode(ARGV[1])
return due_add(KEYS[1], cfg.at, cfg.entry, cfg.missing)
