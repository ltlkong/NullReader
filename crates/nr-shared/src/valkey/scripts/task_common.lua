-- What the task scripts share, after `pool_items.lua`, `sched_add.lua`
-- and `address_running.lua`.
-- A task is a hash
-- (`$TASK_KEY<id>`) of facts each set once; its cancel marker is a set of
-- the steps cancelled (`<task key>$MARKER_SUFFIX`: a parse is cancelled by
-- its step). Every script writes nothing to a task whose hash is gone.

-- Stop `step` of task `task_id`: note it in the cancel marker and say so,
-- for the scraper or parser that runs it.
local function cancel_step(marker, task_id, step)
  redis.call('SADD', marker, tostring(step))
  redis.call('PUBLISH', '$CANCEL_CHANNEL', cjson.encode({task_id = task_id, step_id = step}))
end

-- Make a task live, `todo`: its hash (`task`) with its spec, kept
-- `kept_ms` (until an hour past its deadline), its item in the task pool
-- for planners and its deadline in the timetable (`c`: the task pool and
-- the task's item there, when it is set, its deadline and its entry), in
-- one step: a task is never live without the deadline that ends it.
local function make_task(task, spec, kept_ms, c)
  redis.call('HSET', task, '$F_STATUS', '$TODO', '$F_SPEC', spec)
  redis.call('PEXPIRE', task, kept_ms)
  offer_item(c.pool, c.id, '', c.at)
  due_add('$DUE_KEY', c.deadline, c.entry, false)
end

-- Hand the task back to the planners: count an end and, while it has no
-- result, set its item in the task pool at `h.at` (`h`: the task pool and
-- the task's item there), unless it is there (open, or a planner's claim).
-- Returns 1 when it set the item.
local function hand_back(task, h)
  redis.call('HINCRBY', task, '$F_ENDS', 1)
  if redis.call('HEXISTS', task, '$F_RESULT') == 1 then return 0 end
  return offer_item(h.pool, h.id, '', h.at)
end

-- What moved in the task since a planner read it (`read`: how many times
-- its plan was written, `planned`, and how many times it was handed back,
-- `ends`; `ends` absent for a write that takes no heed of what handed the
-- task back, a parent's close): 'planned' when its plan was written since
-- (the write that did so took the planner's claim out), 'handed_back' when
-- it was handed back since, else nil. The one check of every planner's
-- write.
local function moved_since(task, read)
  if tonumber(redis.call('HGET', task, '$F_PLANNED') or '0') ~= read.planned then
    return 'planned'
  end
  if read.ends and tonumber(redis.call('HGET', task, '$F_ENDS') or '0') ~= read.ends then
    return 'handed_back'
  end
  return nil
end

-- Set the task's item in the task pool at `h.at` (`h` as `hand_back`
-- takes it), letting a planner's claim of it go first: what a due does,
-- so a planner that died holding the task does not keep it from the
-- others.
local function offer_again(h)
  if item_state(h.pool, h.id) == 'claimed' then remove_item(h.pool, h.id) end
  return offer_item(h.pool, h.id, '', h.at)
end

-- Set a step of the task in its pool at `at` (`it`: the step, its pool,
-- its item and tag, its lease end and the lease's entry in the
-- timetable, the exit's address it goes out through), its lease in the
-- timetable, count it as running through its address (`running_add`), and
-- record it with the task (`$F_ITEM<step>`: its pool, item, address and
-- lease entry),
-- for the win and the end to cancel, and whatever ends it to stop
-- counting it.
local function set_step(task, it, at)
  offer_item(it.pool, it.id, it.tag, at)
  due_add('$DUE_KEY', it.lease_end, it.entry, false)
  running_add(it.address, it.id, it.lease_end, at)
  redis.call('HSET', task, '$F_ITEM' .. it.step,
    cjson.encode({pool = it.pool, item = it.id, address = it.address, entry = it.entry}))
end

-- Set a parse of the task (`p`: its parser, its spec, its pool and item,
-- its step) at `at`: kept in the task, recorded with it for the end to
-- cancel and its item set in its pool. It has no lease: the task's
-- deadline ends it.
local function set_parse(task, p, at)
  redis.call('HSET', task, '$F_PARSE' .. p.parser, p.spec)
  redis.call('HSET', task, '$F_PARSE_ITEM' .. p.parser,
    cjson.encode({pool = p.pool, item = p.id, step = p.step}))
  offer_item(p.pool, p.id, '', at)
end

-- Step `step` of the task ended (its report, its being given up): it no
-- longer runs through its address, as its record (`set_step`) names it.
local function step_ended(task, step)
  local raw = redis.call('HGET', task, '$F_ITEM' .. step)
  if not raw then return end
  local it = cjson.decode(raw)
  running_remove(it.address, it.item)
end

-- The ids (strings) of the steps the task set in their pools, by the
-- fields that record them.
local function task_steps(task)
  local steps = {}
  for _, name in ipairs(redis.call('HKEYS', task)) do
    if string.sub(name, 1, #'$F_ITEM') == '$F_ITEM' then
      steps[#steps + 1] = string.sub(name, #'$F_ITEM' + 1)
    end
  end
  return steps
end

-- Whether `step` of the task settled: it reported, or was given up.
local function settled(task, step)
  return redis.call('HEXISTS', task, '$F_ATTEMPT' .. step) == 1
    or redis.call('HEXISTS', task, '$F_FAIL' .. step) == 1
end

-- Cancel every step of task `task_id` that has not settled, but `but`
-- (a step id, or ''), as `set_step` recorded it: its item out of its
-- pool, its lease out of the timetable, no longer counted as running
-- through its address; the cancel marker expires `ttl` ms on when one
-- was.
local function cancel_out(task, marker, task_id, but, ttl)
  local n = 0
  for _, step in ipairs(task_steps(task)) do
    if step ~= but and not settled(task, step) then
      local it = cjson.decode(redis.call('HGET', task, '$F_ITEM' .. step))
      cancel_step(marker, task_id, tonumber(step))
      remove_item(it.pool, it.item)
      redis.call('ZREM', '$DUE_KEY', it.entry)
      running_remove(it.address, it.item)
      n = n + 1
    end
  end
  if n > 0 then redis.call('PEXPIRE', marker, ttl) end
end

-- Cancel every parse of task `task_id` that has no record, as the win
-- recorded it (`$F_PARSE_ITEM<parser>`: its pool, item and step): its
-- item out of its pool, its parser told to stop (by its step); the cancel
-- marker expires `ttl` ms on when one was.
local function cancel_parses(task, marker, task_id, ttl)
  local n = 0
  for _, name in ipairs(redis.call('HKEYS', task)) do
    if string.sub(name, 1, #'$F_PARSE_ITEM') == '$F_PARSE_ITEM' then
      local parser = string.sub(name, #'$F_PARSE_ITEM' + 1)
      if redis.call('HEXISTS', task, '$F_PARSED' .. parser) == 0 then
        local it = cjson.decode(redis.call('HGET', task, name))
        remove_item(it.pool, it.item)
        cancel_step(marker, task_id, it.step)
        n = n + 1
      end
    end
  end
  if n > 0 then redis.call('PEXPIRE', marker, ttl) end
end

-- Give up a step of the task at its lease's end (`g`: its pool and item,
-- its step, the field what is kept goes in (`kept`) and what to keep
-- there by where its item stands (`open`, `claimed`, `absent`), the
-- cancel marker's expiry, the task id and the task's hand-back): keep it,
-- take the item out of its pool, cancel the step a scraper holds and hand
-- the task back. Returns where the item stood.
local function give_up(task, marker, g)
  local state = item_state(g.pool, g.item)
  redis.call('HSET', task, g.kept, g[state])
  remove_item(g.pool, g.item)
  if state == 'claimed' then
    cancel_step(marker, g.task_id, g.step)
    redis.call('PEXPIRE', marker, g.ttl_ms)
  end
  hand_back(task, g.hand)
  return state
end
