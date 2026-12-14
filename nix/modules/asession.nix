# `asession NAME [AGENT]` (nix/asession): packages.asession, which the jj
# modules install (nix/jj), and its check.
_: {
  perSystem =
    { config, pkgs, ... }:
    {
      packages.asession = pkgs.callPackage ../asession/package.nix { };
      # `asession` against a tmux server of its own whose windows run `cat`
      # into a file per pane: what `asession` typed there.
      checks.asession =
        pkgs.runCommand "asession-check"
          {
            # git: `jj workspace add` makes a git worktree in a colocated repo.
            nativeBuildInputs = [
              config.packages.asession
              config.packages.jujutsu
              pkgs.tmux
              pkgs.gitMinimal
            ];
          }
          ''
            export HOME="$TMPDIR"
            cd "$TMPDIR"
            [ -f ${config.packages.asession}/share/zsh/site-functions/_asession ]
            export TMUX_TMPDIR=$TMPDIR
            if asession feat 2> err; then exit 1; fi
            grep -q usage err
            # In iTerm2 without one to talk to (or the iterm2 package): one
            # line that says so. With a cookie, the library asks no osascript
            # for one, and without a home no socket is there: the connection
            # is refused.
            if TERM_PROGRAM=iTerm.app ITERM_SESSION_ID=w0t1p0:A-1 ITERM2_COOKIE=x HOME=/nonexistent \
              asession feat 2> err; then
              exit 1
            fi
            grep -q "^asession: iTerm2's Python API" err
            [ "$(wc -l < err)" -eq 1 ]
            tmux -f /dev/null new-session -d -s s -n main cat
            tmux set -g default-command 'cat > "$TMPDIR/typed$TMUX_PANE"'
            TMUX=$(tmux display -p -t s '#{socket_path},#{pid},0')
            export TMUX
            mkdir ws
            cd ws
            active() { tmux display -p -t s '#{window_name}'; }
            count() { tmux list-windows -t s | wc -l; }
            # The pane of the window that is not automatic-renamed: a target
            # with the name would parse `:`.
            pane() {
              tmux list-windows -t s -F "#{automatic-rename}#{window_name}$(printf '\t')#{pane_id}" |
                awk -F '\t' -v n="0$1" '$1 == n { print $2 }'
            }
            typed() {
              file=$TMPDIR/typed$(pane "$1")
              for _ in $(seq 50); do
                if [ "$(cat "$file" 2> /dev/null)" = "$2" ]; then return; fi
                sleep 0.1
              done
              cat "$file"
              return 1
            }

            # A new window, in this directory, with jt and the agent typed in.
            asession feat
            [ "$(active)" = feat ]
            [ "$(tmux display -p -t "$(pane feat)" '#{pane_current_path}')" = "$(pwd -P)" ]
            typed feat 'jt feat && claude'
            # tmux would parse `:` in a target; the name matches as it is.
            asession x:y claude-kpj
            typed x:y 'jt x:y && claude-kpj'
            # A window that automatic-rename named (after its command) is not
            # the workspace's.
            auto=$(tmux new-window -d -P -F '#{window_id}' -t s)
            sleep 0.5
            name=$(tmux display -p -t "$auto" '#{window_name}')
            [ "$(tmux display -p -t "$auto" '#{automatic-rename}')" = 1 ]
            asession "$name"
            [ "$(count)" -eq 5 ]
            typed "$name" "jt $name && claude"

            # Names that tmux or jj would read otherwise: refused.
            for name in "a b" -x 'a#b' 'a;' ""; do
              if asession "$name" 2> err; then exit 1; fi
              grep -q 'not a workspace name' err
            done
            [ "$(count)" -eq 5 ]

            # An existing window: selected, nothing typed, no new window.
            tmux select-window -t s:=main
            asession feat
            [ "$(active)" = feat ]
            asession x:y
            [ "$(active)" = x:y ]
            sleep 0.5
            [ "$(count)" -eq 5 ]
            typed feat 'jt feat && claude'
            typed x:y 'jt x:y && claude-kpj'

            # Started in a workspace that is gone, as `jj wr` leaves it: a new
            # window in the root of the repository, with a line that says so.
            export JJ_CONFIG="$TMPDIR/jj.toml"
            printf '[user]\nname = "t"\nemail = "t@example.com"\n' > "$JJ_CONFIG"
            jj git init "$TMPDIR/repo" 2> /dev/null
            repo=$(cd "$TMPDIR/repo" && pwd -P)
            mkdir -p "$repo/.claude/worktrees"
            jj -R "$repo" workspace add "$repo/.claude/worktrees/gone" 2> /dev/null
            mkdir "$repo/.claude/worktrees/gone/sub"
            cd "$repo/.claude/worktrees/gone/sub"
            jj workspace forget 2> /dev/null
            rm -r "$repo/.claude/worktrees/gone"
            asession other 2> "$TMPDIR/err"
            [ "$(active)" = other ]
            [ "$(tmux display -p -t "$(pane other)" '#{pane_current_path}')" = "$repo" ]
            typed other 'jt other && claude'
            [ "$(cat "$TMPDIR/err")" = "asession: $repo/.claude/worktrees/gone/sub is gone: starting from $repo" ]
            # The same from `.worktrees`, where `jj wt` made them before.
            cd "$repo"
            mkdir .worktrees
            jj -R "$repo" workspace add "$repo/.worktrees/gone" 2> /dev/null
            cd "$repo/.worktrees/gone"
            jj workspace forget 2> /dev/null
            rm -r "$repo/.worktrees/gone"
            asession old 2> "$TMPDIR/err"
            [ "$(tmux display -p -t "$(pane old)" '#{pane_current_path}')" = "$repo" ]
            [ "$(cat "$TMPDIR/err")" = "asession: $repo/.worktrees/gone is gone: starting from $repo" ]
            # Outside a jj repository: refused, no window.
            mkdir -p "$TMPDIR/plain/gone"
            cd "$TMPDIR/plain/gone"
            rmdir "$TMPDIR/plain/gone"
            if asession plain 2> "$TMPDIR/err"; then exit 1; fi
            grep -q 'is gone, and jj in' "$TMPDIR/err"
            [ "$(count)" -eq 7 ]
            # An existing window needs no directory: selected, nothing said.
            asession feat 2> "$TMPDIR/err"
            cd "$TMPDIR"
            [ "$(active)" = feat ]
            [ ! -s "$TMPDIR/err" ]
            [ "$(count)" -eq 7 ]
            tmux kill-server
            touch "$out"
          '';
    };
}
