{ pkgs ? import <nixpkgs> {} }:
let
  runtimeLibs = with pkgs; [ wayland libxkbcommon vulkan-loader libGL ];
in pkgs.mkShell {
  nativeBuildInputs = with pkgs; [ pkg-config cargo rustc ];
  buildInputs = runtimeLibs;
  shellHook = ''
    export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath runtimeLibs}:/run/opengl-driver/lib:$LD_LIBRARY_PATH"
  '';
}
