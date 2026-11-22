# tofu-sops (tools/tofu-sops). Its tests (real sops, age, git and jj) run in
# the check `tofu-sops-test` (modules/tofu-sops.nix), not in this build: the
# package is in every dev shell with the `tofu` feature, and a failing test
# must not break them.
{
  lib,
  python3Packages,
  opentofu,
  sops,
  age,
  git,
  jujutsu,
  src,
  version,
}:
let
  gitjj = python3Packages.callPackage ../gitjj/package.nix { inherit jujutsu; };
in
python3Packages.buildPythonApplication {
  pname = "tofu-sops";
  pyproject = true;
  inherit src version;
  build-system = [ python3Packages.hatchling ];
  dependencies = [
    python3Packages.blake3
    python3Packages.boto3
    gitjj
    python3Packages.keyring
    python3Packages.opentelemetry-proto
    python3Packages.rfc8785
    python3Packages.rich
  ];
  doCheck = false;
  nativeCheckInputs = [
    python3Packages.pytestCheckHook
    # A local S3 server for the s3 backend's tests.
    python3Packages.moto
  ]
  ++ python3Packages.moto.optional-dependencies.server
  ++ [
    # The test of what `tofu init` records; the others use a fake one.
    opentofu
    sops
    age
    git
    jujutsu
  ];
  # A project's own tofu and sops on PATH take precedence.
  makeWrapperArgs = [
    "--suffix"
    "PATH"
    ":"
    (lib.makeBinPath [
      opentofu
      sops
      git
      jujutsu
    ])
  ];
  meta = {
    description = "Run OpenTofu with a state encrypted by a passphrase from sops";
    mainProgram = "tofu-sops";
  };
}
