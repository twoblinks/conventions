# The jj config with the aliases: a TOML file for a `conf.d` directory.
# With a branch prefix, also the names of `jj git push -c`'s bookmarks.
{
  formats,
  jjx,
  branchPrefix ? null,
}:
let
  exec = command: [
    "util"
    "exec"
    "--"
    "${jjx}/bin/jjx"
    command
  ];
in
(formats.toml { }).generate "conventions.toml" (
  {
    revset-aliases = {
      # Nearest local bookmarks at or below `to` that are not on trunk: one
      # on trunk or behind it is a merged branch or someone else's.
      "closest_bookmark(to)" = "heads(::to & bookmarks() ~ ::trunk())";
      # Nearest commit worth pushing: described and with changes, so the empty
      # working copy on top is skipped.
      "closest_pushable(to)" =
        ''heads(::to & mutable() & ~description(exact:"") & (~empty() | merges()))'';
    };
    aliases = {
      nt = [
        "new"
        "trunk()"
      ];
      tug = [
        "bookmark"
        "move"
        "--from"
        "closest_bookmark(closest_pushable(@))"
        "--to"
        "closest_pushable(@)"
      ];
      on = exec "on";
      push = exec "push";
      pr = exec "pr";
      sync = exec "sync";
      pull = exec "pull";
      tidy = exec "tidy";
      wt = exec "wt";
      wr = exec "wr";
    };
  }
  // (
    if branchPrefix == null then
      { }
    else
      {
        # jj's default is "push-" ++ change_id.short(). For any prefix git
        # allows in a branch name, its JSON string is a jj string literal.
        templates.git_push_bookmark = "${builtins.toJSON branchPrefix} ++ \"push-\" ++ change_id.short()";
      }
  )
)
