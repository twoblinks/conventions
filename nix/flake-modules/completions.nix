# zsh completion files for the dev shell's commands that have none of their
# own (docs/completions.md): a package `devshell-zsh-completions` with a
# `share/zsh/site-functions/_<command>` for each, which the shell's
# XDG_DATA_DIRS then carries to the completion hook like every other
# package's. Packages that ship their files need nothing here.
#
#   perSystem.conventions.completions = {
#     # A command that prints its completion, run at build time.
#     generate.kubectl = { command = "kubectl completion zsh"; packages = [ pkgs.kubectl ]; };
#     # A file: another package's, or written here.
#     files.flux = "${pkgs.fluxcd}/share/zsh/site-functions/_flux";
#   };
#
# `commands` (commands.nix) adds to `files` for its wrappers.
{ core, module, ... }:
{ lib, flake-parts-lib, ... }:
let
  inherit (lib) mkOption types;
in
{
  key = "conventions/completions";
  imports = [ core ];
  options.perSystem = flake-parts-lib.mkPerSystemOption {
    options.conventions.completions = {
      generate = mkOption {
        type = types.attrsOf (
          types.submodule {
            options = {
              command = mkOption {
                type = types.str;
                example = "upctl completion zsh";
                description = "Prints the completion function (`#compdef` first).";
              };
              packages = mkOption {
                type = types.listOf types.package;
                default = [ ];
                description = "On PATH when it runs.";
              };
            };
          }
        );
        default = { };
        description = "Completion functions to generate, by command name.";
      };
      files = mkOption {
        type = types.attrsOf types.path;
        default = { };
        description = "Completion functions to copy, by command name.";
      };
    };
  };
  config.perSystem =
    {
      config,
      pkgs,
      moduleCheck,
      ...
    }:
    let
      cfg = config.conventions.completions;
      names = lib.attrNames cfg.generate ++ lib.attrNames cfg.files;
      package =
        pkgs.runCommand "devshell-zsh-completions"
          {
            nativeBuildInputs = lib.concatMap (g: g.packages) (lib.attrValues cfg.generate);
          }
          (
            builtins.readFile ./completions/build.sh
            + ''
              ${lib.concatStrings (
                lib.mapAttrsToList (name: g: ''
                  generate ${lib.escapeShellArg name} ${g.command}
                '') cfg.generate
              )}
              ${lib.concatStrings (
                lib.mapAttrsToList (name: file: ''
                  copy ${lib.escapeShellArg name} ${file}
                '') cfg.files
              )}
            ''
          );
    in
    {
      devshell.packages = lib.optional (names != [ ]) package;
      checks.module-completions = moduleCheck {
        name = "completions";
        modules = [
          module
          {
            perSystem.conventions.completions = {
              generate.zzgen = {
                command = "printf '#compdef zzgen\\n_arguments\\n'";
              };
              files.zzfile = pkgs.writeText "_zzfile" "#compdef zzfile\n_files\n";
            };
          }
        ];
        script = ''
          # The package's directory is on XDG_DATA_DIRS like any other.
          for d in ''${XDG_DATA_DIRS//:/ }; do
            if [ -f "$d/zsh/site-functions/_zzgen" ]; then found=$d; fi
          done
          [ -n "''${found-}" ]
          head -1 "$found/zsh/site-functions/_zzgen" | grep -qx '#compdef zzgen'
          head -1 "$found/zsh/site-functions/_zzfile" | grep -qx '#compdef zzfile'
        '';
      };
    };
}
