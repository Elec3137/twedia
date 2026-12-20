{
  inputs = {
    nixpkgs.url = "https://channels.nixos.org/nixos-unstable/nixexprs.tar.zst";

    flake-utils.url = "github:numtide/flake-utils";

    nix2flatpak = {
      url = "github:neobrain/nix2flatpak";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.flake-utils.follows = "flake-utils";
    };
  };

  outputs =
    inputs:
    inputs.flake-utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = inputs.nixpkgs.legacyPackages.${system};
        lib = inputs.nixpkgs.lib;

        src = lib.sourceFilesBySuffices ./. [
          "Cargo.toml"
          "Cargo.lock"
          ".rs"
        ];

        cargoToml = fromTOML (builtins.readFile "${src}/Cargo.toml");
        appId = cargoToml.package.metadata.bundle.identifier;
        name = cargoToml.package.name;

        bin =
          {
            rustPlatform,

            pkg-config,

            ffmpeg,
            mpv,

            libxkbcommon,
            libGL,

            libx11,
            libxcursor,
            libxi,

            dbus,

            vulkan-loader,
            wayland,

            makeDesktopItem,
          }:
          let
            dlopenDeps =
              with pkgs;
              [
                # needed for both x11 and wayland
                libxkbcommon

                libGL

                libx11
                libxcursor
                libxi
              ]
              ++ lib.optionals stdenv.hostPlatform.isLinux [
                # libdbus, for rfd
                dbus.lib

                vulkan-loader
                wayland
              ];
          in
          rustPlatform.buildRustPackage {
            inherit name src;

            outputs = [
              "out"
              # for cargo target dir
              "artifacts"
            ];
            nativeBuildInputs = [
              rustPlatform.bindgenHook
              pkg-config
            ];
            buildInputs = [
              ffmpeg
            ]
            ++ dlopenDeps;

            doCheck = false;

            # dlopen needs to know where to look
            env.RUSTFLAGS = "-Clink-arg=-Wl,-rpath,${lib.makeLibraryPath dlopenDeps}";
            # avoid removing the rpaths we need
            dontPatchELF = true;

            cargoLock.lockFile = "${src}/Cargo.lock";

            env.MPV_EXE = "${mpv}/bin/mpv";

            postFixup =
              let
                desktopItem = makeDesktopItem {
                  name = appId;
                  desktopName = name;
                  mimeTypes = cargoToml.package.metadata.bundle.linux_mime_types;
                  icon = "image-x-generic";
                  exec = name;
                };
              in
              /* sh */ ''
                cp -rs "${desktopItem}"/* "$out"

                mv target "$artifacts/"
              '';

            strictDeps = true;
            __structuredAttrs = true;
          };

        default = pkgs.callPackage bin { };
      in
      {
        packages.default = default;

        checks.default-tests = pkgs.stdenv.mkDerivation {
          name = "cargo-test";
          inherit src;

          nativeBuildInputs = with pkgs; [
            rustPlatform.bindgenHook
            rustPlatform.cargoSetupHook
            rustPlatform.cargoCheckHook
            pkg-config
            cargo
          ];
          buildInputs = with pkgs; [
            ffmpeg
          ];

          doCheck = true;
          cargoCheckType = "release";
          cargoCheckNoDefaultFeatures = false;
          cargoDeps = pkgs.rustPlatform.importCargoLock {
            lockFile = "${src}/Cargo.lock";
          };

          env = {
            TESTFILE = pkgs.fetchurl {
              url = "https://github.com/Elec3137/test-files/raw/refs/heads/main/chud.webm";
              hash = "sha256-Z0p6mbJxWloCXzSongUs27XzLPCu9lPSbSSAYbwCHWg=";
            };
            MPV_EXE = "not tested";
          };

          prePatch = ''
            cp --reflink=always -r "${default.artifacts}" ./target
            chmod +w target -R
            mv "target/${pkgs.stdenv.targetPlatform.rust.rustcTargetSpec}/release-tmp" target/release
            find -L -D exec -regex ".*\.cargo.*\-lock.*" -execdir rm "{}" ";"
            ls -la target
          '';

          dontFixup = true;
          installPhase = ''
            mv target "$out"
          '';

          strictDeps = true;
          __structuredAttrs = true;
        };
        packages.flatpak = inputs.nix2flatpak.lib.${system}.mkFlatpak {
          inherit appId;
          developer = "electria";

          package = default.override {
            mpv = "/app/" + pkgs.mpv;
          };

          runtime = "org.freedesktop.Platform/26.08";
          permissions = {
            devices = [
              "dri"
            ];
            sockets = [
              "pulseaudio"
              "fallback-x11"
              "wayland"
            ];
          };
        };

        devShells.default = pkgs.mkShell {
          inputsFrom = [ default ];

          env.RUSTFLAGS = builtins.concatStringsSep " " [
            default.env.RUSTFLAGS
            "-Clink-arg=-fuse-ld=mold"
          ];

          packages = with pkgs; [
            clippy
            rustfmt
            rust-analyzer

            mold
          ];
        };
      }
    );
}
