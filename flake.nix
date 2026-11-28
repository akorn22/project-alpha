{
  description = "Project Alpha: 2D ship combat and universe sim (dev shell)";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    # Rust toolchain from rust-toolchain.toml.
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { nixpkgs, rust-overlay, ... }:
    let
      systems = [ "x86_64-linux" ];
      forAllSystems =
        f:
        nixpkgs.lib.genAttrs systems (
          system:
          f (
            import nixpkgs {
              inherit system;
              overlays = [ rust-overlay.overlays.default ];
            }
          )
        );
    in
    {
      devShells = forAllSystems (pkgs: {
        default =
          let
            # Bevy's native dependencies, see
            # https://github.com/bevyengine/bevy/blob/main/docs/linux_dependencies.md
            # Vulkan, Wayland, xkbcommon and X11 are loaded at runtime (dlopen),
            # so they also go on LD_LIBRARY_PATH.
            runtimeLibs = with pkgs; [
              vulkan-loader
              wayland
              libxkbcommon
              alsa-lib
              udev
              libx11
              libxcursor
              libxi
              libxrandr
            ];
          in
          pkgs.mkShell {
            packages = [
              (pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml)
              pkgs.pkg-config
              pkgs.perf
              pkgs.valgrind
            ];
            buildInputs = runtimeLibs;
            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath runtimeLibs;
          };
      });

      formatter = forAllSystems (pkgs: pkgs.nixfmt);
    };
}
