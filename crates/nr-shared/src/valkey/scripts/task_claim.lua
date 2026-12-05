-- A planner's claim of tasks reads each task whole with it (before
-- `pool_claim.lua`): the item's id (the task's) with every field of the
-- task as a flat list, empty once the task is gone.
local function read(id)
  return {id, redis.call('HGETALL', '$TASK_KEY' .. id)}
end
