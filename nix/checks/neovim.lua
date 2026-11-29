-- Run by neovim.nix in a directory with the test files.
local function check(ok, message)
  if not ok then
    io.stderr:write(message .. "\n")
    vim.cmd("cquit 1")
  end
end

check(vim.v.errmsg == "", "error at startup: " .. vim.v.errmsg)
check(vim.g.colors_name == "zenbones", "colorscheme: " .. tostring(vim.g.colors_name))

-- File, expected filetype, client, and a diagnostic source.
local cases = {
  { "bad.nix", "nix", "nixd", "nixf" },
  { "bad.py", "python", "ruff", "Ruff" },
  { "bad.py", "python", "ty", "ty" },
  { "bad.star", "starlark", "starpls_plain", "starpls" },
  { "BUILD.bazel", "bzl", "starpls_plain", "starpls" },
  { "f.md", "markdown", "marksman" },
}
for _, case in ipairs(cases) do
  local file, filetype, client, source = unpack(case)
  vim.cmd.edit(file)
  local buf = vim.api.nvim_get_current_buf()
  check(vim.bo.filetype == filetype, file .. ": filetype " .. vim.bo.filetype)
  check(vim.treesitter.highlighter.active[buf] ~= nil, file .. ": no tree-sitter highlighting")
  local found = vim.wait(30000, function()
    if #vim.lsp.get_clients({ bufnr = buf, name = client }) == 0 then
      return false
    end
    if not source then
      return true
    end
    for _, d in ipairs(vim.diagnostic.get(buf)) do
      if d.source == source then
        return true
      end
    end
    return false
  end, 100)
  check(found, ("%s: no %s diagnostic from %s"):format(file, source or "attached", client))
end

-- `:edit` reloads the current buffer: the servers detach and attach again,
-- and their diagnostics come back (init.lua). Both have answered by now.
vim.cmd.edit("bad.py")
vim.cmd.edit()
for _, source in ipairs({ "Ruff", "ty" }) do
  local found = vim.wait(30000, function()
    for _, d in ipairs(vim.diagnostic.get(0)) do
      if d.source == source then
        return true
      end
    end
    return false
  end, 100)
  check(found, "bad.py after :edit: no diagnostic from " .. source)
end

for _, file in ipairs({ "f.nix", "f.py", "f.txt" }) do
  vim.cmd.edit(file)
  vim.wait(10000, function()
    return #vim.lsp.get_clients({ bufnr = 0 }) > 0 or vim.bo.filetype == "text"
  end, 100)
  vim.cmd.write()
end
vim.cmd("qa!")
