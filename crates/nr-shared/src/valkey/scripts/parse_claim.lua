-- A parser's claim of parses reads each parse with it (before
-- `pool_claim.lua`). An item's id is `<task id>:<step id>`, the step whose
-- document it parses. Its task is read: its spec, its plan and the parses
-- it set (what builds the parse), and whether the parse was cancelled (1:
-- its step is in the task's cancel marker) before it started. Replies {id,
-- those fields as a flat list (empty once the task is gone), cancelled}.
local function read(id)
  local task, step = string.match(id, '^(.+):(%d+)$')
  if not task then return {id, {}, 0} end
  local key = '$TASK_KEY' .. task
  local all = redis.call('HGETALL', key)
  local fields = {}
  for i = 1, #all, 2 do
    local name = all[i]
    if name == '$F_SPEC' or name == '$F_PLAN'
      or string.sub(name, 1, #'$F_PARSE') == '$F_PARSE' then
      fields[#fields + 1] = name
      fields[#fields + 1] = all[i + 1]
    end
  end
  return {id, fields, redis.call('SISMEMBER', key .. '$MARKER_SUFFIX', step)}
end
