-- An exit's address as the store keys it (`crate::proxy_pool::ExitAddress`):
-- a seed's id, and through a rotating seed's site token the id, '/' and
-- the token.

-- Seed `seed`'s address through its site token `token`.
local function token_address(seed, token)
  return seed .. '/' .. token
end

-- The address an exit (JSON `model::ProxyRef`, decoded) goes out through.
local function exit_address(proxy)
  if type(proxy.token) == 'table' then
    return token_address(proxy.id, proxy.token.token)
  end
  return proxy.id
end

-- The token of `address` when it is seed `seed`'s through a site token,
-- else nil.
local function token_of(address, seed)
  local start = token_address(seed, '')
  if string.sub(address, 1, #start) ~= start then return nil end
  return string.sub(address, #start + 1)
end
