# 開発環境定義 (nix-shell 用)
# Nix を使わない環境では rust-toolchain.toml と標準パッケージマネージャを利用できる。
{
  pkgs ?
    if (builtins.tryEval <nixpkgs>).success then
      import <nixpkgs> { }
    else
      (builtins.getFlake "nixpkgs").legacyPackages.${builtins.currentSystem},
}:
let
  linuxGuiLibs = pkgs.lib.optionals pkgs.stdenv.isLinux [
    pkgs.libGL
    (pkgs.libx11 or pkgs.xorg.libX11)
    (pkgs.libxcursor or pkgs.xorg.libXcursor)
    (pkgs.libxi or pkgs.xorg.libXi)
    pkgs.libxkbcommon
    (pkgs.libxrandr or pkgs.xorg.libXrandr)
    pkgs.vulkan-loader
    pkgs.wayland
  ];
in
pkgs.mkShell {
  packages = [
    pkgs.cargo
    pkgs.clippy
    pkgs.git
    pkgs.nodejs_22
    pkgs.pkg-config
    pkgs.rust-analyzer
    pkgs.rustc
    pkgs.rustfmt
  ] ++ linuxGuiLibs;

  LD_LIBRARY_PATH = pkgs.lib.optionalString pkgs.stdenv.isLinux (
    pkgs.lib.makeLibraryPath linuxGuiLibs
  );
}
