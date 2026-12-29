{
  description = "clockblock: self-hosted screen time tracking and blocking";

  # Development shell: `nix develop` (Rust with the Android targets,
  # cargo-ndk, JDK 17, Gradle, Node for the extension tests, PostgreSQL
  # for the server tests and `scripts/dev-postgres.sh`).
  # Packages: `clockblock-server`, a static Linux binary, and
  # `server-image`, a container image holding only that binary
  # (docs/server.md §6). Both build on macOS too: the only C is ring's, and
  # clang alone compiles it. `scripts/push-server-image.sh` sends the image
  # to a registry.
  # The Android SDK itself comes from Android Studio (ANDROID_HOME); the
  # Gradle build installs the NDK it needs into it.
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, fenix, ... }:
    let
      systems = [ "aarch64-darwin" "x86_64-darwin" "x86_64-linux" "aarch64-linux" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system:
        f nixpkgs.legacyPackages.${system} fenix.packages.${system});
      version = (nixpkgs.lib.importTOML ./Cargo.toml).workspace.package.version;

      # The Rust workspace only: a change to the apps or the docs doesn't
      # rebuild the server. Cargo wants every member's manifest and sources.
      serverSource = nixpkgs.lib.fileset.toSource {
        root = ./.;
        fileset = nixpkgs.lib.fileset.unions [
          ./Cargo.toml
          ./Cargo.lock
          ./model
          ./core
          ./desktop
          ./mobile
          ./server
        ];
      };

      # The server for one Linux architecture: "x86_64" or "aarch64".
      serverFor = pkgs: fx: arch:
        let
          target = "${arch}-unknown-linux-musl";
          targetVar = "${arch}_unknown_linux_musl";
          rust = fx.combine [
            fx.stable.cargo
            fx.stable.rustc
            fx.targets.${target}.stable.rust-std
          ];
        in
        pkgs.stdenv.mkDerivation {
          pname = "clockblock-server";
          inherit version;
          src = serverSource;
          cargoDeps = pkgs.rustPlatform.importCargoLock { lockFile = ./Cargo.lock; };
          nativeBuildInputs = [ rust pkgs.rustPlatform.cargoSetupHook ];
          # Rust's own linker and musl: static, whatever builds it.
          # ring (TLS) has C and assembly: clang targets Linux from anywhere,
          # and ring needs no libc headers when told so. The last flag skips
          # mm_malloc.h, which clang's x86 intrinsics include and which wants
          # stdlib.h.
          env = {
            "CARGO_TARGET_${pkgs.lib.toUpper targetVar}_LINKER" = "rust-lld";
            "CC_${targetVar}" = "${pkgs.llvmPackages.clang-unwrapped}/bin/clang";
            "AR_${targetVar}" = "${pkgs.llvmPackages.bintools-unwrapped}/bin/llvm-ar";
            "CFLAGS_${targetVar}" = "-nostdlibinc -DRING_CORE_NOSTDLIBINC=1 -D__MM_MALLOC_H";
          };
          buildPhase = ''
            runHook preBuild
            cargo build --release --offline --locked --target ${target} -p clockblock-server
            runHook postBuild
          '';
          installPhase = ''
            runHook preInstall
            install -Dm755 target/${target}/release/clockblock-server -t $out/bin
            runHook postInstall
          '';
          # The tests need a PostgreSQL server: `cargo test`, not here.
          doCheck = false;
          # A Linux binary; the build machine's strip may not know it.
          dontStrip = true;
          dontPatchELF = true;
          meta.mainProgram = "clockblock-server";
        };

      # No shell, no libc, no root: `kubectl exec … -- /bin/clockblock-server`
      # is the way in.
      imageFor = pkgs: fx: arch:
        pkgs.dockerTools.buildLayeredImage {
          name = "clockblock-server";
          # Which commit it is, not just which version.
          tag = "${version}-${self.shortRev or "dirty"}";
          architecture = { x86_64 = "amd64"; aarch64 = "arm64"; }.${arch};
          contents = [ (serverFor pkgs fx arch) ];
          config = {
            Entrypoint = [ "/bin/clockblock-server" ];
            Cmd = [ "serve" "--migrate" ];
            Env = [ "CLOCKBLOCK_LISTEN=0.0.0.0:8080" ];
            ExposedPorts."8080/tcp" = { };
            User = "65532:65532";
            Labels."org.opencontainers.image.source" = "https://github.com/eyouga/clockblock";
          };
        };
    in
    {
      packages = forAll (pkgs: fx: {
        clockblock-server = serverFor pkgs fx "x86_64";
        server-image = imageFor pkgs fx "x86_64";
        server-image-arm64 = imageFor pkgs fx "aarch64";
      });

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
          # Only what the server's tests need, for CI. A newer PostgreSQL than
          # the default shell's, so both get tested.
          server = pkgs.mkShell {
            packages = [ fx.stable.cargo fx.stable.rustc pkgs.postgresql_18 ];
          };
        });
    };
}
