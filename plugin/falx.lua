vim.api.nvim_create_user_command("FalxView", function()
  require("falx").toggle()
end, { desc = "show or hide the falx viewer for this buffer" })
