-- A scraper's claim of steps reads each step with it (before
-- `pool_claim.lua`). An item's id is `<task id>:<step id>`. A background
-- step's job is kept under its own key; a task's step is read from its
-- task: every field of the task but the steps' records (what builds the
-- step's job), and whether the step was cancelled (1) before it started.
-- Replies {id, the background job or nil, the task's fields as a flat
-- list (empty once the task is gone), cancelled}.
local function read(id)
  local task, step = string.match(id, '^(.+):(%d+)$')
  if not task then return {id, false, {}, 0} end
  local job = redis.call('GET', '$BACKGROUND_JOB' .. task)
  if job then return {id, job, {}, 0} end
  local key = '$TASK_KEY' .. task
  local all = redis.call('HGETALL', key)
  local fields = {}
  for i = 1, #all, 2 do
    if string.sub(all[i], 1, #'$F_ATTEMPT') ~= '$F_ATTEMPT' then
      fields[#fields + 1] = all[i]
      fields[#fields + 1] = all[i + 1]
    end
  end
  return {id, false, fields, redis.call('SISMEMBER', key .. '$MARKER_SUFFIX', step)}
end
