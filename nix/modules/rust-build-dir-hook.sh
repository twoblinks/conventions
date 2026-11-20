# Setup hook (pkgs.rustBuildDirHook of overlays.rust): maps the build
# directory to /build in the paths that rustc and the C compiler write into
# binaries (panic locations, file!(), __FILE__, debug info). Nix's sandbox
# builds in /build; without it (macOS, CI runners) the directory is
# different in every build, e.g. /nix/var/nix/builds/nix-<pid>-<random>.
# The sources of the vendored crates are below it too (cargoSetupHook copies
# them to cargo-vendor-dir).
#
# cargo joins the rustflags of all matching [target] tables, so the remap is
# a [target.'cfg(all())'] table in $NIX_BUILD_TOP/.cargo/config.toml, which
# cargo reads in every directory below; nixpkgs' cargoSetupHook appends its
# own [target.<host>] table (frame pointers) to the same file. RUSTFLAGS
# replaces all those tables: when the derivation sets it, the remap is
# appended to it too. A build that exports RUSTFLAGS itself, e.g. in
# preBuild, must append "$rustBuildDirFlags".

rustBuildDirMap() {
  local dir physical
  local -a dirs=("$NIX_BUILD_TOP")
  physical=$(cd "$NIX_BUILD_TOP" && pwd -P)
  if [[ $physical != "$NIX_BUILD_TOP" ]]; then
    dirs+=("$physical")
  fi

  rustBuildDirFlags=""
  local toml=""
  for dir in "${dirs[@]}"; do
    rustBuildDirFlags+="${rustBuildDirFlags:+ }--remap-path-prefix=$dir=/build"
    toml+="\"--remap-path-prefix=$dir=/build\", "
    NIX_CFLAGS_COMPILE="${NIX_CFLAGS_COMPILE:-}${NIX_CFLAGS_COMPILE:+ }-ffile-prefix-map=$dir=/build"
  done
  export NIX_CFLAGS_COMPILE
  # macOS: ld64 hashes the debug map's object file paths (N_OSO) into
  # LC_UUID, before stripping removes the map.
  if [[ $OSTYPE == darwin* ]]; then
    NIX_LDFLAGS="${NIX_LDFLAGS:-}${NIX_LDFLAGS:+ }-oso_prefix $physical/"
    export NIX_LDFLAGS
  fi

  mkdir -p "$NIX_BUILD_TOP/.cargo"
  printf "[target.'cfg(all())']\nrustflags = [%s]\n" "$toml" >>"$NIX_BUILD_TOP/.cargo/config.toml"

  if [[ -n ${RUSTFLAGS:-} ]]; then
    export RUSTFLAGS="$RUSTFLAGS $rustBuildDirFlags"
  fi
}

if [[ -n ${NIX_BUILD_TOP:-} && -z ${rustBuildDirMapped:-} ]]; then
  rustBuildDirMapped=1
  rustBuildDirMap
fi
