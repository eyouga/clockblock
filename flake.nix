{
  description = "clockblock: self-hosted screen time tracking and blocking";

  # Development shell: `nix develop` (Rust with the Android targets,
  # cargo-ndk, JDK 17, Gradle, Node for the extension tests, PostgreSQL
  # for the server tests and `scripts/dev-postgres.sh`).
  # The Android SDK itself comes from Android Studio (ANDROID_HOME); the
  # Gradle build installs the NDK it needs into it.
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { nixpkgs, fenix, ... }:
    let
      systems = [ "aarch64-darwin" "x86_64-darwin" "x86_64-linux" "aarch64-linux" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system:
        f nixpkgs.legacyPackages.${system} fenix.packages.${system});
    in
    {
      devShells = forAll (pkgs: fx:
        let
          rust = fx.combine [
            fx.stable.cargo
            fx.stable.rustc
            fx.stable.clippy
            fx.stable.rustfmt
            fx.stable.rust-src
            fx.targets.aarch64-linux-android.stable.rust-std
            fx.targets.x86_64-linux-android.stable.rust-std
          ];
        in
        {
          default = pkgs.mkShell {
            packages = [ rust pkgs.cargo-ndk pkgs.jdk17 pkgs.gradle pkgs.nodejs pkgs.postgresql_17 ];
            shellHook = ''
              export ANDROID_HOME="''${ANDROID_HOME:-$HOME/Library/Android/sdk}"
              export JAVA_HOME="${pkgs.jdk17.home}"
            '';
          };
        });
    };
}
