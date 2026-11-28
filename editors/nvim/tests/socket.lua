-- The plugin linked to a viewer over a socket, with a pipe server in
-- this neovim standing in for the viewer. The test reads what the
-- plugin sends and answers as the viewer would.
--
--   nvim --clean --headless -l editors/nvim/tests/socket.lua

local here = vim.fn.fnamemodify(debug.getinfo(1, "S").source:sub(2), ":p:h")
vim.opt.runtimepath:prepend(vim.fn.fnamemodify(here, ":h"))

local falx = require("falx")
-- a viewer started in place of the socket's would fail the test
falx.setup({ cmd = { "false" }, debounce = 10 })
vim.cmd.runtime("plugin/falx.lua")

local failures = 0
local function check(name, ok, detail)
  if ok then
    print("ok    " .. name)
  else
    failures = failures + 1
    print("FAIL  " .. name .. (detail and (": " .. detail) or ""))
  end
end

-- the stand-in viewer: one connection at a time, its lines kept
local path = vim.fn.tempname() .. ".sock"
local server = vim.uv.new_pipe(false)
assert(server:bind(path))
local lines_in = {}
local connections = 0
local client = nil
local pending = ""
server:listen(1, function()
  client = vim.uv.new_pipe(false)
  server:accept(client)
  connections = connections + 1
  client:read_start(function(_, data)
    if data then
      pending = pending .. data
      for line in pending:gmatch("([^\n]*)\n") do
        table.insert(lines_in, line)
      end
      pending = pending:match("[^\n]*$")
    elseif client then
      client:close()
      client = nil
    end
  end)
end)

local function texts()
  local out = {}
  for _, line in ipairs(lines_in) do
    local message = vim.json.decode(line)
    if message.type == "text" then
      table.insert(out, message)
    end
  end
  return out
end

local function wait_for_texts(n)
  vim.wait(2000, function()
    return #texts() >= n
  end, 10)
  return texts()
end

local function answer(message)
  client:write(vim.json.encode(message) .. "\n")
end

local function hooks(b)
  return #vim.api.nvim_get_autocmds({ group = "falx_view", buffer = b })
end

-- neovim as the viewer's "Edit in neovim" opens it: the file loaded,
-- then `connect` from neovim's command line
vim.cmd("edit " .. vim.fn.fnameescape(vim.fn.tempname() .. ".falx"))
local buf = vim.api.nvim_get_current_buf()
vim.api.nvim_buf_set_lines(buf, 0, -1, false, { "\\documentclass{article}", "\\begin{document}", "Hi." })
falx.connect(path)

local sent = wait_for_texts(1)
check("connect links the buffer to the socket", connections == 1, tostring(connections))
check(
  "and sends its text",
  sent[1] and sent[1].text == "\\documentclass{article}\n\\begin{document}\nHi.\n" and sent[1].path == vim.api.nvim_buf_get_name(buf),
  vim.inspect(sent[1])
)

vim.api.nvim_buf_set_lines(buf, 2, 3, false, { "Hello." })
vim.cmd("silent write")
sent = wait_for_texts(2)
check("a write sends the text over the socket", sent[2] and sent[2].text:find("Hello.", 1, true) ~= nil, vim.inspect(sent[2]))

-- "\begin" starts at byte 24
answer({ type = "goto", offset = 26 })
vim.wait(2000, function()
  local cursor = vim.api.nvim_win_get_cursor(0)
  return cursor[1] == 2 and cursor[2] == 2
end, 10)
local cursor = vim.api.nvim_win_get_cursor(0)
check("a goto over the socket moves the cursor", cursor[1] == 2 and cursor[2] == 2, vim.inspect(cursor))

answer({ type = "error", offset = 24, message = "no" })
local function errors()
  return vim.diagnostic.get(buf, { severity = vim.diagnostic.severity.ERROR })
end
vim.wait(2000, function()
  return #errors() > 0
end, 10)
local found = errors()
check("an error over the socket shows as a diagnostic", #found == 1 and found[1].lnum == 1 and found[1].col == 0, vim.inspect(found))

vim.cmd("FalxView")
vim.wait(2000, function()
  return client == nil
end, 10)
check(":FalxView in the linked buffer closes the socket", client == nil)
check("and unhooks the buffer", hooks(buf) == 0)
check("and clears its diagnostics", #errors() == 0)

vim.env.FALX_SOCKET = path
vim.cmd("FalxView")
vim.wait(2000, function()
  return connections == 2 and #texts() >= 3
end, 10)
check(":FalxView with FALX_SOCKET connects to that viewer", connections == 2 and #texts() >= 3, tostring(connections))

client:close()
client = nil
vim.wait(2000, function()
  return hooks(buf) == 0
end, 10)
check("a viewer that closes the socket unlinks the buffer", hooks(buf) == 0)

server:close()
vim.fn.delete(path)
falx.setup({ cmd = { "sh", "-c", "cat > /dev/null" } })
vim.cmd("FalxView")
check(":FalxView with a stale FALX_SOCKET starts a viewer of its own", hooks(buf) > 0)
falx.stop()

print(failures == 0 and "all passed" or (failures .. " failed"))
vim.cmd(failures == 0 and "qa!" or "cq!")
