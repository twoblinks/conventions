# Interactive and debugging tools for working anywhere: on a host, in a dev
# container. Nothing here needs hardware or privileges; a host's own
# configuration adds the host tools. Yazi without its previewers (ffmpeg,
# ImageMagick, poppler, ...: about 350 MB) unless `yaziPreviewers`: it then
# previews text only. `htop = null`: none, for a configured one of its own.
# btop shows GPUs: NVIDIA on Linux (it loads libnvidia-ml from the driver at
# runtime) and Apple Silicon (built in on aarch64-darwin).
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
  # cudaSupport only adds /run/opengl-driver/lib, where NixOS puts the
  # driver's libraries, to btop's RUNPATH: no CUDA, nothing unfree.
  (if stdenv.hostPlatform.isLinux then btop.override { cudaSupport = true; } else btop)
  lsof
  ltrace
  psmisc # killall, fuser, pstree
  strace
]
++ lib.optional (htop != null) htop
