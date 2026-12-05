-- Load the seed file once. KEYS[1] = the marker that it was loaded,
-- KEYS[2] = the seeds' hash. cfg: the marker's value (`at`) and the seeds
-- (`seeds`: each its id and JSON). Sets the marker only if it is absent
-- and, in the same step, adds each seed to the hash unless one with that
-- id is already there. Replies the ids already there, or nil when the
-- marker was set before.
local cfg = cjson.decode(ARGV[1])
if not redis.call('SET', KEYS[1], cfg.at, 'NX') then return false end
local kept = {}
for _, seed in ipairs(cfg.seeds) do
  if redis.call('HSETNX', KEYS[2], seed[1], seed[2]) == 0 then
    kept[#kept + 1] = seed[1]
  end
end
return kept
