# The repository without what Rust builds never read, so that changes there
# keep the Rust checks cached: the Nix and CI directories, build outputs and
# Markdown. A workspace whose crates read Markdown (`include_str!`) sets
# `conventions.rust.workspace.src` itself.
{ lib }:
src:
lib.cleanSourceWith {
  inherit src;
  name = "rust-source";
  filter =
    path: type:
    let
      rel = lib.removePrefix "${toString src}/" (toString path);
      top = lib.head (lib.splitString "/" rel);
    in
    !(lib.elem top [
      ".agents"
      ".claude"
      ".conventions"
      ".direnv"
      ".github"
      "nix"
      "target"
    ])
    && !lib.hasPrefix "result" top
    && !(type == "regular" && lib.hasSuffix ".md" (baseNameOf path));
}
