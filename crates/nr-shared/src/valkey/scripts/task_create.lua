-- Create a task, after `pool_items.lua`, `sched_add.lua`,
-- `address_running.lua` and `task_common.lua`. KEYS[1] = its hash. cfg: its
-- spec (`spec`), how long it is kept (`kept_ms`), as `make_task` takes it
-- (`make`), the task pool, the task's item there (its id), when it is set
-- and its deadline with its entry in the timetable; and the parses it is
-- made with (`parses`, a parse task's of its uploaded file, each as
-- `set_parse` takes it; a parse task is never made with none). A task made
-- with none is made live (`make_task`). One made with parses is made live,
-- `running`, its parses set, with its deadline in the timetable and no
-- item in the task pool: their records hand it back. Replies 1.
local cfg = cjson.decode(ARGV[1])
if #cfg.parses == 0 then
  make_task(KEYS[1], cfg.spec, cfg.kept_ms, cfg.make)
  return 1
end
redis.call('HSET', KEYS[1], '$F_STATUS', '$RUNNING', '$F_SPEC', cfg.spec)
redis.call('PEXPIRE', KEYS[1], cfg.kept_ms)
due_add('$DUE_KEY', cfg.make.deadline, cfg.make.entry, false)
for _, p in ipairs(cfg.parses) do set_parse(KEYS[1], p, cfg.make.at) end
return 1
