-- Neovim of the conventions flake (nix/neovim/, docs/neovim.md).
-- Servers and formatters are used where they are on PATH: from a dev shell,
-- or bundled by package.nix.

vim.loader.enable()

-- Options

local o = vim.opt
o.number = true
o.signcolumn = "yes" -- no jumps when diagnostics come and go
o.undofile = true
o.ignorecase = true
o.smartcase = true
o.expandtab = true
o.shiftwidth = 4
o.tabstop = 4
o.scrolloff = 4
o.splitright = true
o.splitbelow = true
o.updatetime = 300
o.list = true
o.listchars = { tab = "» ", trail = "·", nbsp = "␣" }

vim.api.nvim_create_autocmd("FileType", {
  pattern = { "nix", "lua", "yaml", "json", "markdown" },
  callback = function()
    vim.bo.shiftwidth = 2
    vim.bo.tabstop = 2
  end,
})
vim.api.nvim_create_autocmd("FileType", {
  pattern = { "markdown", "gitcommit", "jjdescription" },
  callback = function()
    vim.wo.spell = true
    vim.wo.linebreak = true
  end,
})

-- Colours: few hues, contrast for structure. Light or dark follows the
-- terminal's background.

vim.cmd.colorscheme("zenbones")

-- Diagnostics stand out against the muted colours: a curly underline, the
-- line number in the severity's colour, the message at the end of the line
-- for errors and warnings. `<C-w>d` shows all of them in a float.

local severity = vim.diagnostic.severity
vim.diagnostic.config({
  severity_sort = true,
  underline = true,
  update_in_insert = false,
  signs = {
    numhl = {
      [severity.ERROR] = "DiagnosticSignError",
      [severity.WARN] = "DiagnosticSignWarn",
    },
  },
  virtual_text = { severity = { min = severity.WARN }, spacing = 2, source = "if_many" },
  float = { border = "rounded", source = true },
})
for _, name in ipairs({ "Error", "Warn", "Info", "Hint" }) do
  local underline = "DiagnosticUnderline" .. name
  local hl = vim.api.nvim_get_hl(0, { name = underline, link = false })
  hl.undercurl, hl.underline = true, nil
  hl.sp = hl.sp or vim.api.nvim_get_hl(0, { name = "Diagnostic" .. name, link = false }).fg
  vim.api.nvim_set_hl(0, underline, hl)
end

-- Tree-sitter highlighting, where there is a grammar.

vim.treesitter.language.register("starlark", { "bzl", "starlark", "tiltfile" })
vim.api.nvim_create_autocmd("FileType", {
  callback = function(args)
    pcall(vim.treesitter.start, args.buf)
  end,
})

-- Completion, with LSP, paths, snippets and words of the buffer.

require("blink.cmp").setup({
  keymap = { preset = "default" },
  completion = { documentation = { auto_show = true, auto_show_delay_ms = 300 } },
  signature = { enabled = true },
})

-- Language servers. Neovim's defaults map K (hover), grn (rename),
-- gra (code action), grr (references), gri (implementation), CTRL-] (go to
-- definition), [d and ]d (diagnostics).

local function server(name, config)
  if config then
    vim.lsp.config(name, config)
  end
  vim.lsp.enable(name)
end

server("nixd")

server("rust_analyzer", {
  settings = { ["rust-analyzer"] = { check = { command = "clippy" } } },
})

-- ty for types, hover and navigation; ruff for lints and fixes.
server("ty")
server("ruff")
vim.api.nvim_create_autocmd("LspAttach", {
  callback = function(args)
    local client = vim.lsp.get_client_by_id(args.data.client_id)
    if client and client.name == "ruff" then
      client.server_capabilities.hoverProvider = false
    end
  end,
})

-- Pull diagnostics after a client detached from a buffer, as `:edit` does
-- when it reloads one. Neovim 0.12 then drops the buffer's diagnostics
-- but keeps the server's result id: after attaching again it asks with
-- that id, the server answers "unchanged" (ty does), and the buffer shows
-- none of that server's diagnostics until the next change. Ask once more
-- without the id. TODO: remove once Neovim forgets the id on detach too
-- (its master branch does).
local detached = {} -- buffer -> client id -> true
vim.api.nvim_create_autocmd("LspDetach", {
  callback = function(args)
    detached[args.buf] = detached[args.buf] or {}
    detached[args.buf][args.data.client_id] = true
  end,
})
local on_diagnostic = vim.lsp.handlers["textDocument/diagnostic"]
vim.lsp.handlers["textDocument/diagnostic"] = function(err, result, ctx)
  local clients = detached[ctx.bufnr]
  if result and clients and clients[ctx.client_id] then
    local client = vim.lsp.get_client_by_id(ctx.client_id)
    if result.kind == "unchanged" and ctx.params.previousResultId and client then
      local params = vim.deepcopy(ctx.params)
      params.previousResultId = nil
      client:request(ctx.method, params, nil, ctx.bufnr)
      return
    end
    clients[ctx.client_id] = nil
  end
  return on_diagnostic(err, result, ctx)
end

-- In a Bazel workspace with Bazel's builtins and labels. Elsewhere plain
-- Starlark: starpls would run `bazel info`, and bazelisk download Bazel,
-- only to fail.
local bazel = { "MODULE.bazel", "WORKSPACE", "WORKSPACE.bazel" }
local filetypes = { "bzl", "starlark", "tiltfile" }
server("starpls", {
  filetypes = filetypes,
  root_dir = function(buf, on_dir)
    local root = vim.fs.root(buf, bazel)
    if root then
      on_dir(root)
    end
  end,
})
server("starpls_plain", {
  cmd = { "starpls", "server", "--bazel_path=false" },
  filetypes = filetypes,
  handlers = {
    -- It still reports the failure, which is expected here.
    ["window/showMessage"] = function(err, result, ctx)
      if not result.message:find("Bazel configuration", 1, true) then
        vim.lsp.handlers["window/showMessage"](err, result, ctx)
      end
    end,
  },
  root_dir = function(buf, on_dir)
    if not vim.fs.root(buf, bazel) then
      on_dir(vim.fs.root(buf, { ".jj", ".git" }))
    end
  end,
})

server("marksman")

-- Formatting on save, and cleanup where there is no formatter.
-- `:FormatDisable` turns it off (`!`: for this buffer), `:FormatEnable` on;
-- `:noautocmd w` saves once without.

local cleanup = { "trim_whitespace", "trim_newlines" }

-- The formatters if they are all there, else cleanup.
local function or_cleanup(names)
  return function(buf)
    for _, name in ipairs(names) do
      if not require("conform").get_formatter_info(name, buf).available then
        return cleanup
      end
    end
    return names
  end
end

local formatters = {
  ["_"] = cleanup,
  nix = or_cleanup({ "nixfmt" }),
  python = or_cleanup({ "ruff_organize_imports", "ruff_format" }),
  -- rustfmt through rust-analyzer, which knows the crate's edition.
  rust = { "trim_whitespace", "trim_newlines", lsp_format = "prefer" },
}

require("conform").setup({
  formatters_by_ft = formatters,
  default_format_opts = { lsp_format = "fallback" },
  format_on_save = function(buf)
    if vim.g.autoformat == false or vim.b[buf].autoformat == false then
      return
    end
    return { timeout_ms = 2000 }
  end,
})
o.formatexpr = "v:lua.require'conform'.formatexpr()"

vim.api.nvim_create_user_command("FormatDisable", function(args)
  if args.bang then
    vim.b.autoformat = false
  else
    vim.g.autoformat = false
  end
end, { bang = true, desc = "No formatting on save (!: for this buffer)" })
vim.api.nvim_create_user_command("FormatEnable", function()
  vim.g.autoformat = nil
  vim.b.autoformat = nil
end, { desc = "Formatting on save" })

-- Personal additions, if any.

local personal = vim.fn.stdpath("config") .. "/local.lua"
if vim.uv.fs_stat(personal) then
  dofile(personal)
end
