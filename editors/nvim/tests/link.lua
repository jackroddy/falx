-- The plugin's side of the link, with `sh -c 'cat > FILE'` standing in
-- for the viewer: what the plugin sends lands in FILE, and the test
-- hands the plugin the viewer's messages itself. The stand-in does not
-- read the text, so it need not be falx.
--
--   nvim --clean --headless -l editors/nvim/tests/link.lua

local here = vim.fn.fnamemodify(debug.getinfo(1, "S").source:sub(2), ":p:h")
vim.opt.runtimepath:prepend(vim.fn.fnamemodify(here, ":h"))

local sent_file = vim.fn.tempname()
local falx = require("falx")
falx.setup({ cmd = { "sh", "-c", "cat > " .. vim.fn.shellescape(sent_file) }, debounce = 10 })

local failures = 0
local function check(name, ok, detail)
  if ok then
    print("ok    " .. name)
  else
    failures = failures + 1
    print("FAIL  " .. name .. (detail and (": " .. detail) or ""))
  end
end

-- the messages of one type sent so far
local function sent_messages(type)
  local out = {}
  if vim.fn.filereadable(sent_file) == 1 then
    for _, line in ipairs(vim.fn.readfile(sent_file)) do
      local message = vim.json.decode(line)
      if message.type == type then
        table.insert(out, message)
      end
    end
  end
  return out
end

local function wait_for(type, n)
  vim.wait(2000, function()
    return #sent_messages(type) >= n
  end, 10)
  return sent_messages(type)
end

local function errors()
  return vim.diagnostic.get(0, { severity = vim.diagnostic.severity.ERROR })
end

local original = {
  "\\documentclass{article}",
  "\\begin{document}",
  "alpha beta",
  "\\end{document}",
}
vim.api.nvim_buf_set_lines(0, 0, -1, false, original)
vim.api.nvim_buf_set_name(0, vim.fn.getcwd() .. "/first.falx")
local buf = vim.api.nvim_get_current_buf()
falx.start()

local sent = wait_for("text", 1)
check("text is the lines joined with newlines", sent[1] and sent[1].text == table.concat(original, "\n") .. "\n", vim.inspect(sent[1]))
check("text names the buffer's file", sent[1] and sent[1].path:match("first%.falx$") ~= nil, vim.inspect(sent[1]))

local cursors = wait_for("cursor", 1)
check("the cursor goes with it, as a byte offset", cursors[1] and cursors[1].offset == 0, vim.inspect(cursors[1]))

vim.api.nvim_win_set_cursor(0, { 3, 6 })
vim.api.nvim_exec_autocmds("CursorMoved", { buffer = buf })
cursors = wait_for("cursor", 2)
local beta = #original[1] + #original[2] + 2 + 6
check("a moved cursor is sent", cursors[2] and cursors[2].offset == beta, vim.inspect(cursors))

vim.api.nvim_buf_set_lines(0, 2, 3, false, { "gamma" })
vim.api.nvim_exec_autocmds("BufWritePost", { buffer = buf })
sent = wait_for("text", 2)
check("a write sends the text again", sent[2] and sent[2].text:find("gamma", 1, true) ~= nil, vim.inspect(sent[2]))

-- the viewer's "goto" at the start of "gamma" is row 3, column 0
local row, col = falx._position(buf, #original[1] + #original[2] + 2)
check("a byte offset is a row and a column", row == 3 and col == 0, row .. ":" .. col)
falx._receive({ type = "goto", offset = #original[1] + #original[2] + 2 + 2 })
check("goto moves the cursor", vim.deep_equal(vim.api.nvim_win_get_cursor(0), { 3, 2 }), vim.inspect(vim.api.nvim_win_get_cursor(0)))

falx._receive({ type = "error", offset = #original[1] + 1, message = "no" })
local found = errors()
check(
  "error shows where it is",
  #found == 1 and found[1].lnum == 1 and found[1].col == 0 and found[1].message == "no" and found[1].source == "falx",
  vim.inspect(found)
)
falx._receive({ type = "ok" })
check("ok clears it", #errors() == 0, vim.inspect(errors()))

-- :FalxView in another buffer moves the running viewer to it. A new
-- stand-in would truncate the file, so the count only grows if the
-- same viewer gets the second buffer.
vim.wait(100)
local before = #sent_messages("text")
vim.cmd("enew")
local second = vim.api.nvim_get_current_buf()
vim.api.nvim_buf_set_name(second, "second.falx")
vim.api.nvim_buf_set_lines(second, 0, -1, false, { "other" })
falx.toggle()
sent = wait_for("text", before + 1)
check(
  "toggle in another buffer sends that buffer to the same viewer",
  #sent > before and sent[#sent].text == "other\n" and sent[#sent].path:match("second%.falx$") ~= nil,
  vim.inspect(sent[#sent])
)
local function hooks(b)
  return #vim.api.nvim_get_autocmds({ group = "falx_view", buffer = b })
end
check("the first buffer's autocmds are gone", hooks(buf) == 0, tostring(hooks(buf)))
check("the second buffer has them", hooks(second) > 0, tostring(hooks(second)))

-- the viewer's "open" for a tab whose buffer is loaded shows that
-- buffer and moves the link to it
falx._receive({ type = "error", offset = 0, message = "no" })
before = #sent_messages("text")
falx._receive({ type = "open", path = vim.api.nvim_buf_get_name(buf) })
sent = wait_for("text", before + 1)
check("open shows the loaded buffer", vim.api.nvim_get_current_buf() == buf, tostring(vim.api.nvim_get_current_buf()))
check(
  "and sends its text",
  #sent > before and sent[#sent].path == vim.api.nvim_buf_get_name(buf) and sent[#sent].text:find("gamma", 1, true) ~= nil,
  vim.inspect(sent[#sent])
)
check("and moves the autocmds to it", hooks(buf) > 0 and hooks(second) == 0, hooks(buf) .. " " .. hooks(second))
local left = vim.diagnostic.get(second, { severity = vim.diagnostic.severity.ERROR })
check("and clears the diagnostics of the buffer it left", #left == 0, vim.inspect(left))

-- an "open" for a file no buffer has loaded edits it
local third = vim.fn.tempname() .. ".falx"
vim.fn.writefile({ "third" }, third)
before = #sent_messages("text")
falx._receive({ type = "open", path = third })
sent = wait_for("text", before + 1)
local shown = vim.api.nvim_get_current_buf()
check("open edits a file no buffer has", vim.api.nvim_buf_get_name(shown) == third, vim.api.nvim_buf_get_name(shown))
check(
  "and sends its text",
  #sent > before and sent[#sent].path == third and sent[#sent].text == "third\n",
  vim.inspect(sent[#sent])
)
check("and moves the autocmds to it", hooks(shown) > 0 and hooks(buf) == 0, hooks(shown) .. " " .. hooks(buf))

falx.toggle()
check("toggle in the shown buffer closes the viewer", hooks(shown) == 0)
vim.fn.delete(third)

-- a viewer that fails: it reads one line, writes a panic to stderr and
-- exits with status 101, as a Rust panic does
falx.setup({ cmd = { "sh", "-c", "read line; echo 'thread main panicked' >&2; exit 101" } })
local notices = {}
local notify = vim.notify
vim.notify = function(message, level)
  table.insert(notices, { message = message, level = level })
end
vim.api.nvim_set_current_buf(buf)
falx.start()
vim.wait(2000, function()
  return #notices > 0
end, 10)
local notice = notices[1] and notices[1].message or ""
check("a failed exit is reported with its status", notice:find("status 101", 1, true) ~= nil, notice)
check("the report carries the viewer's stderr", notice:find("panicked", 1, true) ~= nil, notice)
check("the view closes", hooks(buf) == 0, tostring(hooks(buf)))
local moved = pcall(vim.api.nvim_win_set_cursor, 0, { 2, 0 })
vim.api.nvim_exec_autocmds("CursorMoved", { buffer = buf })
check("a cursor move after the exit raises nothing", moved)
vim.notify = notify

falx.stop()
vim.fn.delete(sent_file)
print(failures == 0 and "all passed" or (failures .. " failed"))
vim.cmd(failures == 0 and "qa!" or "cq!")
