# Interactive and debugging tools for working anywhere: on a host, in a dev
# container. Nothing here needs hardware or privileges; a host's own
# configuration adds the host tools. Yazi without its previewers (ffmpeg,
# ImageMagick, poppler, ...: about 350 MB) unless `yaziPreviewers`: it then
# previews text only. `htop = null`: none, for a configured one of its own.
# `jujutsu = null`: none, for one installed elsewhere, such as by the jj module.
# btop shows NVIDIA GPUs on NixOS with the driver, and Apple Silicon GPUs.
{
  pkgs,
  yaziPreviewers ? false,
  htop ? pkgs.htop,
  jujutsu ? pkgs.jujutsu,
}:
with pkgs;
[
  dig
  fd
  jjui
  jq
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
  # btop loads libnvidia-ml at runtime. cudaSupport only adds
  # /run/opengl-driver/lib, where NixOS puts the driver's libraries, to its
  # RUNPATH: no CUDA, nothing unfree. Not found elsewhere (dev container).
  (if stdenv.hostPlatform.isLinux then btop.override { cudaSupport = true; } else btop)
  lsof
  ltrace
  psmisc # killall, fuser, pstree
  strace
]
++ lib.optional (htop != null) htop
++ lib.optional (jujutsu != null) jujutsu
