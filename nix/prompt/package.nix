# The prompt as a package: a starship config per kind of machine and
# share/prompt/init.sh, which bash and zsh source. Container images add it and
# source init.sh; the NixOS and nix-darwin modules do that for every user.
{
  lib,
  stdenv,
  formats,
  runCommand,
  starship,
  # Defaults for init.sh: where the machine runs, and whether it is a VM.
  location ? "local",
  platform ? "host",
}:
let
  prompt = import ./settings.nix { inherit lib; };
  toml = formats.toml { };
  configs = lib.listToAttrs (
    map (
      kind:
      lib.nameValuePair (prompt.name kind) (
        toml.generate "${prompt.name kind}.toml" (
          prompt.settings ({ macos = stdenv.hostPlatform.isDarwin; } // kind)
        )
      )
    ) prompt.all
  );
in
assert lib.assertOneOf "location" location prompt.locations;
assert lib.assertOneOf "platform" platform [
  "host"
  "vm"
];
runCommand "prompt"
  {
    passthru = { inherit configs; };
    meta.description = "starship prompt that shows what kind of machine it runs on";
  }
  ''
    mkdir -p $out/share/prompt
    ${lib.concatStrings (
      lib.mapAttrsToList (name: file: ''
        ln -s ${file} $out/share/prompt/${name}.toml
      '') configs
    )}
    substitute ${./init.sh} $out/share/prompt/init.sh \
      --subst-var-by configs $out/share/prompt \
      --subst-var-by starship ${lib.getExe starship} \
      --subst-var-by location ${location} \
      --subst-var-by platform ${platform}
  ''
