# Renders the prompt package's configs with starship and runs init.sh in bash
# and zsh.
{
  lib,
  stdenv,
  runCommand,
  starship,
  zsh,
  git,
  jujutsu,
  prompt,
}:
let
  inherit (import ../prompt/settings.nix { inherit lib; }) symbols;
  os = if stdenv.hostPlatform.isDarwin then symbols.apple else symbols.linux;
in
runCommand "prompt-check"
  {
    nativeBuildInputs = [
      starship
      zsh
      git
      jujutsu
    ];
  }
  ''
    export HOME=$TMPDIR TZ=UTC
    cd "$TMPDIR"
    share=${prompt}/share/prompt
    render() {
      STARSHIP_CONFIG=$share/$1.toml starship prompt --terminal-width 100 --status "''${2:-0}"
    }
    has() {
      grep -qF -- "$2" <<<"$1" || { echo "missing '$2' in:"; echo "$1"; exit 1; }
    }
    hasnt() {
      if grep -qF -- "$2" <<<"$1"; then echo "unexpected '$2' in:"; echo "$1"; exit 1; fi
    }

    # starship asks the system for the name of the process's account; $USER is
    # only its fallback.
    me=$(id -un)
    line=$(USER=not-this render local-host)
    has "$line" "${os}"
    has "$line" "$me@"
    hasnt "$line" "not-this"
    has "$line" "+00:00"
    has "$line" "❯"
    hasnt "$line" "${symbols.network}"

    line=$(render dedicated-vm-root 101)
    has "$line" "${symbols.network} ${symbols.vm} ${os}"
    has "$line" "✘ 101"
    has "$line" "#"
    hasnt "$line" "$me@"

    line=$(render cloud-vm)
    has "$line" "${symbols.cloud} ${os}"
    hasnt "$line" "${symbols.vm}"

    line=$(K8S_CLUSTER_NAME=c1 K8S_NAMESPACE_NAME=ns K8S_POD_NAME=pod-1 render dedicated-pod)
    has "$line" "${symbols.network} ${symbols.kubernetes}"
    has "$line" "$me@c1"
    has "$line" "ns/"
    has "$line" "pod-1"
    hasnt "$line" "${os}"

    line=$(IN_NIX_SHELL=impure render local-host)
    has "$line" "❄ dev"
    hasnt "$line" "dev off"
    line=$(CONVENTIONS_DEV_SHELL_OFF=1 render local-host)
    has "$line" "❄ dev off"

    line=$(CONVENTIONS_JJ='kmqr Fix [x] $y' render local-host-jj)
    has "$line" "jj kmqr Fix [x] \$y"
    hasnt "$line" "⎇"
    line=$(CONVENTIONS_JJ_BOOKMARK='feat*' CONVENTIONS_JJ='kmqr Fix' render local-host-jj)
    has "$line" "⎇ feat*"
    has "$line" "jj kmqr Fix"

    # init.sh: config choice and the dev shell check, in both shells.
    mkdir -p repo/.git repo/sub plain/.git outer/ws/.jj
    touch repo/.envrc outer/.envrc
    export JJ_CONFIG=$TMPDIR/jj.toml
    printf '[user]\nname = "t"\nemail = "t@example.com"\n' > "$JJ_CONFIG"
    jj git init --quiet jjrepo
    mkdir jjrepo/sub
    echo a > jjrepo/a
    jj -R jjrepo commit --quiet -m ""
    echo b > jjrepo/b
    jj -R jjrepo commit --quiet -m "Parse the configuration files of every kind
    and more"
    jj -R jjrepo bookmark create --quiet feat -r @-
    jj -R jjrepo new --quiet
    jj git init --quiet jjwip
    echo a > jjwip/a
    jj -R jjwip status > /dev/null
    # With an origin: a change on trunk, without and with another bookmark
    # on trunk's commit.
    git init -q --bare -b main origin.git
    jj git init --quiet jjtrunk
    echo a > jjtrunk/a
    jj -R jjtrunk commit --quiet -m init
    jj -R jjtrunk bookmark create --quiet main -r @-
    jj -R jjtrunk git remote add origin "$TMPDIR/origin.git"
    jj -R jjtrunk git push --quiet -b main
    echo b > jjtrunk/b
    jj -R jjtrunk describe --quiet -m "On trunk"
    jj git clone --quiet origin.git jjstray
    jj -R jjstray bookmark create --quiet stray -r main
    echo c > jjstray/c
    jj -R jjstray describe --quiet -m "On trunk too"
    script='
      . '"$share"'/init.sh
      case $STARSHIP_CONFIG in */cloud-pod.toml) ;; *) echo "config: $STARSHIP_CONFIG"; exit 1 ;; esac
      [ "$K8S_POD_NAME" = pod-2 ] || { echo "pod: $K8S_POD_NAME"; exit 1; }
      cd repo/sub && __prompt_repo
      [ "''${CONVENTIONS_DEV_SHELL_OFF-}" = 1 ] || { echo "no dev shell found"; exit 1; }
      IN_NIX_SHELL=impure __prompt_repo
      [ -z "''${CONVENTIONS_DEV_SHELL_OFF-}" ] || { echo "dev shell off inside one"; exit 1; }
      cd ../../plain && __prompt_repo
      [ -z "''${CONVENTIONS_DEV_SHELL_OFF-}" ] || { echo "dev shell found in plain"; exit 1; }
      case $STARSHIP_CONFIG in */cloud-pod.toml) ;; *) echo "config in git: $STARSHIP_CONFIG"; exit 1 ;; esac
      cd ../outer/ws && __prompt_repo
      [ -z "''${CONVENTIONS_DEV_SHELL_OFF-}" ] || { echo "dev shell found above a jj workspace"; exit 1; }
      [ -z "''${CONVENTIONS_JJ-}" ] || { echo "jj in a broken workspace: $CONVENTIONS_JJ"; exit 1; }
      # @ is empty: its parent.
      cd ../../jjrepo/sub && __prompt_repo
      case $STARSHIP_CONFIG in */cloud-pod-jj.toml) ;; *) echo "config in jj: $STARSHIP_CONFIG"; exit 1 ;; esac
      case $CONVENTIONS_JJ in ????*" Parse the configuration files…") ;; *) echo "jj: $CONVENTIONS_JJ"; exit 1 ;; esac
      env | grep -q "^CONVENTIONS_JJ=" || { echo "CONVENTIONS_JJ not exported"; exit 1; }
      [ "$CONVENTIONS_JJ_BOOKMARK" = feat ] || { echo "bookmark: $CONVENTIONS_JJ_BOOKMARK"; exit 1; }
      env | grep -q "^CONVENTIONS_JJ_BOOKMARK=" || { echo "CONVENTIONS_JJ_BOOKMARK not exported"; exit 1; }
      # @ has changes but no description; the root is empty.
      cd ../../jjwip && __prompt_repo
      case $CONVENTIONS_JJ in ????*" (no description)") ;; *) echo "jj wip: $CONVENTIONS_JJ"; exit 1 ;; esac
      [ -z "''${CONVENTIONS_JJ_BOOKMARK-}" ] || { echo "bookmark in wip: $CONVENTIONS_JJ_BOOKMARK"; exit 1; }
      # On trunk: the trunk bookmark, which jj push picks; with another one
      # there both, and jj push asks.
      cd ../jjtrunk && __prompt_repo
      [ "$CONVENTIONS_JJ_BOOKMARK" = main ] || { echo "bookmark on trunk: $CONVENTIONS_JJ_BOOKMARK"; exit 1; }
      cd ../jjstray && __prompt_repo
      [ "$CONVENTIONS_JJ_BOOKMARK" = main,stray ] || { echo "bookmarks on trunk: $CONVENTIONS_JJ_BOOKMARK"; exit 1; }
      cd .. && __prompt_repo
      [ -z "''${CONVENTIONS_JJ-}" ] || { echo "jj outside: $CONVENTIONS_JJ"; exit 1; }
    '
    export MACHINE_LOCATION=cloud KUBERNETES_SERVICE_HOST=10.0.0.1 HOSTNAME=pod-2
    bash -c "$script"
    zsh -f -c "$script"

    touch $out
  ''
