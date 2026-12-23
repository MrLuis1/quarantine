-- Written by `quarantine init` (personal.clipboard). Loaded from lua/config/options.lua.
-- LazyVim leaves the clipboard empty over SSH; OSC 52 sends yanks to the Mac clipboard through
-- the terminal. Paste comes from the terminal (Cmd+V) or the unnamed register: the VM never
-- reads the Mac clipboard.
local osc52 = require("vim.ui.clipboard.osc52")
local function paste()
  return { vim.fn.split(vim.fn.getreg(""), "\n"), vim.fn.getregtype("") }
end
vim.g.clipboard = {
  name = "OSC 52 (copy only)",
  copy = { ["+"] = osc52.copy("+"), ["*"] = osc52.copy("*") },
  paste = { ["+"] = paste, ["*"] = paste },
}
vim.opt.clipboard = "unnamedplus"
