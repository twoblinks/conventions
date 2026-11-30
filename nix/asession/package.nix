# `asession NAME [AGENT]` (asession.py) with its zsh and bash completion,
# tmux and jj from PATH, and iTerm2's Python API where nixpkgs has it (macOS).
{
  lib,
  python3,
  runCommand,
}:
let
  python = python3.withPackages (
    ps: lib.optional (lib.meta.availableOn python3.stdenv.hostPlatform ps.iterm2) ps.iterm2
  );
in
# Not a shell script: in a directory that is gone, bash first prints
# `shell-init: error retrieving current directory`.
runCommand "asession"
  {
    meta.mainProgram = "asession";
    meta.description = "tmux window or iTerm2 tab per jj workspace, with an agent in it";
  }
  ''
    mkdir -p "$out/bin" "$out/share/zsh/site-functions" "$out/share/bash-completion/completions"
    {
      echo '#!${lib.getExe python}'
      cat ${./asession.py}
    } > "$out/bin/asession"
    chmod +x "$out/bin/asession"
    cp ${./_asession} "$out/share/zsh/site-functions/_asession"
    cp ${./asession.bash} "$out/share/bash-completion/completions/asession"
  ''
