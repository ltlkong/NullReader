-- Write a filing of an origin's templates. KEYS[1] = the origin's
-- templates hash. cfg: the version the filer read (`version`), the origin
-- (`origin`), the template's id (`id`), its JSON (`template`, what is
-- published of it too) and until when it is kept (`until`, unix ms).
-- Written only when the hash is still at that version (its field
-- `$TEMPLATE_VERSION`); then the version is the next, the template's
-- field expires at its time (hash-field expiry: no sweep), the hash itself
-- at the latest of its templates' times (a template's time never comes
-- earlier: one of one page that merges is kept longer, and each filing
-- renews), the version field never by itself, and the filing published on
-- `$HELD_TEMPLATES`. Replies 1 when it wrote, else 0.
local cfg = cjson.decode(ARGV[1])
local version = tonumber(redis.call('HGET', KEYS[1], '$TEMPLATE_VERSION') or '0')
if version ~= tonumber(cfg.version) then return 0 end
local now = string.format('%d', version + 1)
redis.call('HSET', KEYS[1], cfg.id, cfg.template, '$TEMPLATE_VERSION', now)
redis.call('HPEXPIREAT', KEYS[1], cfg['until'], 'FIELDS', 1, cfg.id)
if redis.call('PEXPIRETIME', KEYS[1]) < tonumber(cfg['until']) then
  redis.call('PEXPIREAT', KEYS[1], cfg['until'])
end
redis.call('PUBLISH', '$HELD_TEMPLATES', 'filed\t' .. cfg.origin .. '\t' .. now .. '\t' .. cfg.template)
return 1
