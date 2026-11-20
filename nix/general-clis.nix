# Interactive and debugging tools for working anywhere: on a host, in a dev
# container. Nothing here needs hardware or privileges; a host's own
# configuration adds the host tools. Yazi without its previewers (ffmpeg,
# ImageMagick, poppler, ...: about 350 MB) unless `yaziPreviewers`: it then
# previews text only. `htop = null`: none, for a configured one of its own.
{
  pkgs,
  yaziPreviewers ? false,
  htop ? pkgs.htop,
}:
with pkgs;
[
  dig
  fd
  jjui
  jq
  jujutsu
  netcat-openbsd
  openssl # s_client, x509: inspect served certificates
  ripgrep
  # The previewers are optionalDeps.
  (
    if yaziPreviewers then
      yazi
    else
      yazi.override {
        optionalDeps = [
          jq
          fd
          ripgrep
          fzf
          zoxide
        ];
      }
  )

  # Processes and tracing.
  btop
  lsof
  ltrace
  psmisc # killall, fuser, pstree
  strace
]
++ lib.optional (htop != null) htop
