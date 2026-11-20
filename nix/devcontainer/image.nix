# A dev container image: a Linux userland with Nix, direnv and the prompt.
# The container's /nix is a volume, which keeps what Nix downloads and builds
# when the container is recreated: entering a repository (direnv) loads its
# dev shell into it once.
#
# The volume hides the image's own /nix, so its paths are copied into the
# volume before a container of a new image starts: `devcontainer-sync-store`,
# run by `devc build` in a container of the image with the volume elsewhere.
# `devcontainer-gc` collects the garbage of the volume's store, weekly when
# the container starts.
#
# The coding agents (`agents`: Claude Code, Codex) keep their state in the
# volume too, where `devc build` copies the host's logins
# (`devcontainer-agent-logins`).
#
# The result is a nixpkgs `streamLayeredImage` script: run it and pipe its
# output to `docker load` or `podman load`.
{
  lib,
  pkgs,
  name,
  # Store paths to include as they are, not on PATH.
  storePaths ? [ ],
  # On PATH in every shell, also outside a repository.
  packages ? [ ],
  # The coding agents' CLIs, on PATH: their state is in the volume.
  agents ? [ ],
  user ? "dev",
  uid ? 1000,
  gid ? 1000,
  # direnv loads `.envrc` files below these directories without `direnv
  # allow`. The workspace is the user's own checkout.
  trustedDirs ? [ "/workspaces" ],
  # Libraries for programs built outside Nix, such as the VS Code server,
  # loaded through nix-ld.
  nixLdLibraries ? [ ],
  knownHosts ? "",
  nixConf ? "",
  # Nix collects garbage when a build or download leaves less free space,
  # until there is `maxFree`.
  minFree ? 3 * 1024 * 1024 * 1024,
  maxFree ? 10 * 1024 * 1024 * 1024,
  # devcontainer-gc drops direnv's shells of checkouts unused for longer.
  keepShellsDays ? 30,
  prompt,
}:
let
  home = "/home/${user}";
  # The userland and the general CLIs (../general-clis.nix: jj, yazi,
  # htop, ...).
  basePackages =
    (with pkgs; [
      bashInteractive
      bash-completion
      cacert
      coreutils
      curl
      diffutils
      direnv
      file
      findutils
      gawk
      getent
      git
      gnugrep
      gnused
      gnutar
      gzip
      less
      ncurses
      nix
      openssh
      procps
      tree
      unzip
      util-linuxMinimal
      which
      xz
      zstd
    ])
    ++ import ../general-clis.nix { inherit pkgs; };
  # Where devcontainer-gc and direnv keep their state: in the volume, with
  # the store whose roots it holds.
  state = "/nix/var/devcontainer";
  # The agents' configuration directories (CLAUDE_CONFIG_DIR, CODEX_HOME),
  # the user's alone: they hold the logins.
  agentHomes = "${state}/agents";
  # Makes the agents' directories under ROOT, the user's (UID:GID).
  mkAgentHomes = root: owner: ''
    mkdir -p ${root}${agentHomes}/claude ${root}${agentHomes}/codex
    chown -R ${owner} ${root}${agentHomes}
    chmod -R go= ${root}${agentHomes}
  '';

  # Run as root in a container of this image, with the volume at
  # TARGET/nix: copies the image's store paths into the volume's store and
  # makes them roots, of this image and the one before, whose container may
  # still run. They belong to the container's user (UID, GID: the dev
  # container CLI may give it the host user's), who collects the garbage.
  syncStore = pkgs.writeShellApplication {
    name = "devcontainer-sync-store";
    text = ''
      target=$1
      uid=''${2:-${toString uid}}
      gid=''${3:-${toString gid}}
      store="local?root=$target"
      paths=$(nix path-info --all | sort)
      nix copy --all --no-check-sigs --to "$store"
      roots=$target/nix/var/nix/gcroots/devcontainer
      image=$(sha256sum <<< "$paths" | cut -c 1-32)
      if [ ! -d "$roots/$image" ]; then
        mkdir -p "$roots/$image.new"
        for path in $paths; do
          ln -s "$path" "$roots/$image.new/''${path#/nix/store/}"
        done
        mv "$roots/$image.new" "$roots/$image"
      fi
      touch "$roots/$image"
      find "$roots" -mindepth 1 -maxdepth 1 -printf '%T@ %f\n' | sort -rn | tail -n +3 \
        | while read -r _ old; do rm -rf "''${roots:?}/$old"; done
      mkdir -p "$target${state}"
      copies=()
      for path in $paths; do
        copies+=("$target$path")
      done
      chown -R -h "$uid:$gid" "''${copies[@]}" "$target/nix/var"
      chown "$uid:$gid" "$target/nix" "$target/nix/store"
      chmod 1777 "$target/nix/store"
      # Not the agents' directories, which hold logins: also those of an
      # image before, when this one has no agents. Not through links,
      # such as the roots: they point into the store.
      find "$target/nix/var" -path "$target${agentHomes}" -prune \
        -o ! -type l -exec chmod a+rwX {} +
      ${lib.optionalString (agents != [ ]) (mkAgentHomes "\"$target\"" "\"$uid:$gid\"")}
    '';
  };

  # Run as root like devcontainer-sync-store, after it, with the host's
  # logins on stdin: {"claude": {"credentials": ..., "account": ...},
  # "codex": {"auth": ...}}, each part optional. A login replaces the
  # volume's unless that is as new (it may have been refreshed in the
  # container). With Claude Code's login, its account, without the
  # onboarding.
  agentLogins = pkgs.writeShellApplication {
    name = "devcontainer-agent-logins";
    runtimeInputs = [ pkgs.jq ];
    text = ''
      target=$1
      uid=''${2:-${toString uid}}
      gid=''${3:-${toString gid}}
      homes=$target${agentHomes}
      umask 077
      mkdir -p "$homes/claude" "$homes/codex"
      input=$(mktemp -p "$homes")
      trap 'rm -f "$input"' EXIT
      cat > "$input"
      # FILE becomes the input's FIELD, unless it is the same or FILE's
      # KEY is at least as large: a later expiry or refresh. Without a KEY
      # on either side (an API key), the input's. Fails when FILE stays.
      put() {
        local file=$1 field=$2 key=$3
        if ! jq -e "$field | objects" "$input" > "$file.new"; then
          rm -f "$file.new"
          return 1
        fi
        local keep="\$new[0] == . or ((\$new[0] | $key) as \$n | ($key) as \$o
          | \$n != null and \$o != null and \$n <= \$o)"
        if [ -e "$file" ] && jq -e --slurpfile new "$file.new" "$keep" "$file" > /dev/null 2>&1; then
          rm "$file.new"
          return 1
        fi
        # Fatal: set -e is off in a function whose status is tested.
        mv "$file.new" "$file" || exit 1
        echo "devcontainer-agent-logins: copied ''${file#"$homes/"}"
      }
      put "$homes/codex/auth.json" .codex.auth .last_refresh || true
      copied=false
      put "$homes/claude/.credentials.json" .claude.credentials .claudeAiOauth.expiresAt && copied=true
      # The account of the host's credentials: when they were copied, or
      # the volume has no account.
      config=$homes/claude/.claude.json
      if jq -e '.claude.credentials | objects' "$input" > /dev/null \
        && jq -e '.claude.account | objects' "$input" > /dev/null \
        && { $copied || ! jq -e '.oauthAccount' "$config" > /dev/null 2>&1; }; then
        # Empty or not valid JSON: anew.
        if [ ! -s "$config" ] || ! jq empty "$config" 2> /dev/null; then
          echo '{}' > "$config"
        fi
        jq --slurpfile input "$input" \
          '. + {hasCompletedOnboarding: true, oauthAccount: $input[0].claude.account}' \
          "$config" > "$config.new"
        mv "$config.new" "$config"
      fi
      ${mkAgentHomes "\"$target\"" "\"$uid:$gid\""}
    '';
  };

  # Weekly, when the container starts: drops direnv's shells of checkouts
  # that are gone or were not entered for keepShellsDays days, then
  # collects the garbage.
  gc = pkgs.writeShellApplication {
    name = "devcontainer-gc";
    text = ''
      mkdir -p ${state}
      stamp=${state}/last-gc
      if [ "''${1-}" != --now ] && [ -e "$stamp" ] && [ -z "$(find "$stamp" -mtime +6)" ]; then
        exit 0
      fi
      touch "$stamp"
      for layout in ${state}/direnv/*/; do
        [ -d "$layout" ] || continue
        source=$(cat "$layout/source" 2> /dev/null || true)
        if [ -z "$source" ] || [ ! -d "$source" ] \
          || [ -n "$(find "$layout/source" -mtime +${toString keepShellsDays})" ]; then
          echo "devcontainer-gc: dropping the shell of ''${source:-$layout}"
          rm -rf "$layout"
        fi
      done
      nix-collect-garbage --delete-older-than ${toString keepShellsDays}d
    '';
  };

  env = pkgs.buildEnv {
    name = "${name}-env";
    paths =
      basePackages
      ++ packages
      ++ agents
      ++ [
        syncStore
        gc
      ]
      ++ lib.optional (agents != [ ]) agentLogins;
    pathsToLink = [
      "/bin"
      "/share/bash-completion"
      "/share/terminfo"
    ];
  };

  # The default libraries of NixOS's programs.nix-ld
  # (nixos/modules/programs/nix-ld.nix in nixpkgs), so that a program runs
  # as on NixOS hosts with nix-ld; libsystemd and libudev without the rest
  # of systemd. ICU for .NET programs, such as some VS Code extensions'
  # servers.
  ldLibraries = pkgs.symlinkJoin {
    name = "${name}-nix-ld-libraries";
    paths = map lib.getLib (
      (with pkgs; [
        zlib
        zstd
        stdenv.cc.cc
        curl
        openssl
        attr
        libssh
        bzip2
        libxml2
        acl
        libsodium
        util-linux
        xz
        systemdLibs
        icu
      ])
      ++ nixLdLibraries
    );
  };
  # Where programs built for other Linux distributions look for the dynamic
  # loader: /lib64/ld-linux-x86-64.so.2, /lib/ld-linux-aarch64.so.1.
  ldPath = lib.removeSuffix "\n" (builtins.readFile "${pkgs.nix-ld}/nix-support/ldpath");

  direnvConfig = pkgs.writeTextDir "etc/direnv/direnvrc" ''
    source ${pkgs.nix-direnv}/share/nix-direnv/direnvrc
    # Caches outside the checkout, which is shared with the host, whose store
    # holds other paths: in the volume, so that their roots outlive the
    # container. With the checkout and when it was last entered, for
    # devcontainer-gc.
    direnv_layout_dir() {
      local dir
      dir=${state}/direnv/$(echo -n "$PWD" | sha1sum | cut -d ' ' -f 1)
      mkdir -p "$dir" && echo "$PWD" > "$dir/source"
      echo "$dir"
    }
  '';
  direnvToml = (pkgs.formats.toml { }).generate "direnv.toml" {
    # Quiet: no status lines or variable diff; errors and the shell's own
    # line (`menu`) still show.
    global = {
      hide_env_diff = true;
      log_format = "-";
    };
    whitelist.prefix = trustedDirs;
  };

  bashrc = pkgs.writeText "bashrc" ''
    # Interactive shells only, so that scripts are unaffected.
    [[ $- == *i* ]] || return
    export PAGER=''${PAGER:-less}
    # The completions of the packages on PATH.
    export XDG_DATA_DIRS=/share:''${XDG_DATA_DIRS:-/usr/local/share:/usr/share}
    . ${pkgs.bash-completion}/share/bash-completion/bash_completion
    eval "$(direnv hook bash)"
    . ${prompt}/share/prompt/init.sh
  '';
  profile = pkgs.writeText "profile" ''
    # Login shells: the interactive setup too (bash reads /etc/bashrc only
    # in shells that are not login shells).
    if [ -n "''${BASH_VERSION-}" ]; then
      . /etc/bashrc
    fi
  '';

  passwd = pkgs.writeText "passwd" ''
    root:x:0:0:root:/root:/bin/bash
    ${user}:x:${toString uid}:${toString gid}::${home}:/bin/bash
    nobody:x:65534:65534:nobody:/var/empty:/bin/false
  '';
  group = pkgs.writeText "group" ''
    root:x:0:
    ${user}:x:${toString gid}:
    nogroup:x:65534:
  '';

  nixConfFile = pkgs.writeText "nix.conf" ''
    experimental-features = nix-command flakes
    # Single-user Nix: no build users, and no sandbox, which needs
    # privileges that a container usually lacks.
    build-users-group =
    sandbox = false
    min-free = ${toString minFree}
    max-free = ${toString maxFree}
    ${nixConf}'';

  # The image metadata of the dev container specification: the defaults of
  # every devcontainer.json that uses this image.
  metadata = [
    {
      remoteUser = user;
      containerUser = user;
      containerEnv.DEVCONTAINER = "1";
      # In the background: the container is ready meanwhile.
      postStartCommand = "devcontainer-gc >> ${state}/gc.log 2>&1 &";
    }
  ];

  # Real files, not links to the store: the dev container tools edit
  # passwd and group to give the user the host's UID.
  fakeRootCommands = ''
    mkdir -p etc/ssh etc/nix usr/bin root tmp ${lib.removePrefix "/" home} $(dirname .${ldPath})
    install -m 644 ${passwd} etc/passwd
    install -m 644 ${group} etc/group
    install -m 644 ${bashrc} etc/bashrc
    install -m 644 ${profile} etc/profile
    install -m 644 ${nixConfFile} etc/nix/nix.conf
    install -m 644 ${direnvToml} etc/direnv/direnv.toml
    printf '%s' ${lib.escapeShellArg knownHosts} > etc/ssh/ssh_known_hosts
    printf 'ID=nixos\nNAME="${name}"\n' > etc/os-release
    # A directory, not a link into the store: runtimes such as OrbStack add
    # their certificates to it.
    mkdir -p etc/ssl/certs
    ln -s ${pkgs.cacert}/etc/ssl/certs/* etc/ssl/certs/
    ln -s ${pkgs.coreutils}/bin/env usr/bin/env
    ln -s ${pkgs.nix-ld}/libexec/nix-ld .${ldPath}
    chmod 1777 tmp
    # VS Code's server checks for a glibc in the usual places; nix-ld
    # provides it instead.
    touch tmp/vscode-skip-server-requirements-check
    chown ${toString uid}:${toString gid} ${lib.removePrefix "/" home}
    chmod 700 root
    # Writable by any user: the dev container tools may change the user's
    # UID to the host's, and Nix needs to add to the store.
    mkdir -p nix/store nix/var/nix/profiles/per-user/${user}
    # Left by loading the database; the store layers have no links.
    rm -rf nix/store/.links
    chmod 1777 nix/store
    chown -R ${toString uid}:${toString gid} nix/var
    chmod -R a+rwX nix/var
    ${lib.optionalString (agents != [ ]) (mkAgentHomes "." "${toString uid}:${toString gid}")}
  '';

  imageEnv = [
    "PATH=${home}/.nix-profile/bin:/bin"
    "USER=${user}"
    "HOME=${home}"
    "LANG=C.UTF-8"
    "TERMINFO_DIRS=/share/terminfo"
    "SSL_CERT_FILE=/etc/ssl/certs/ca-bundle.crt"
    "NIX_SSL_CERT_FILE=/etc/ssl/certs/ca-bundle.crt"
    "DIRENV_CONFIG=/etc/direnv"
    "NIX_LD=${pkgs.stdenv.cc.bintools.dynamicLinker}"
    "NIX_LD_LIBRARY_PATH=${ldLibraries}/lib"
  ]
  ++ lib.optionals (agents != [ ]) [
    "CLAUDE_CONFIG_DIR=${agentHomes}/claude"
    "CODEX_HOME=${agentHomes}/codex"
  ];

  # The store paths of the image's files and settings, in its Nix database
  # with them (it holds the closure of `contents`): devcontainer-sync-store
  # copies what the database has.
  storeRoot = pkgs.writeTextDir "share/devcontainer/store-root" (
    lib.concatLines ([ fakeRootCommands ] ++ imageEnv ++ map toString storePaths)
  );
in
pkgs.dockerTools.streamLayeredImage {
  inherit name;
  contents = [
    env
    storeRoot
    direnvConfig
  ];
  includeNixDB = true;
  # The store belongs to the user: single-user Nix.
  inherit uid gid;
  uname = user;
  gname = user;
  inherit fakeRootCommands;
  config = {
    User = user;
    WorkingDir = home;
    Cmd = [
      "/bin/bash"
      "-l"
    ];
    Env = imageEnv;
    Labels = {
      "devcontainer.metadata" = builtins.toJSON metadata;
    }
    # devc copies the host's logins only into an image with
    # devcontainer-agent-logins.
    // lib.optionalAttrs (agents != [ ]) { "devc.agent-logins" = "true"; };
  };
  passthru = {
    inherit env storeRoot agentLogins;
  };
}
