-- Create a task, after `pool_items.lua`, `sched_add.lua`,
-- `seed_running.lua` and `task_common.lua`. KEYS[1] = its hash. cfg: its
-- spec (`spec`), how long it is kept (`kept_ms`) and, as `make_task`
-- takes it (`make`), the task pool, the task's item there (its id), when
-- it is set, its deadline with its entry in the timetable, when it was
-- made and, for a scrape, the key of its request. The task is made live
-- (`make_task`), or made the follower of the open task that holds that
-- key. Replies 1.
local cfg = cjson.decode(ARGV[1])
make_task(KEYS[1], cfg.spec, cfg.kept_ms, cfg.make)
return 1
