{
  nixConfig = {
    extra-substituters = [
      "https://electria.cachix.org"
    ];
    extra-trusted-public-keys = [
      "electria.cachix.org-1:chLVqnfvWe83Dx0m0uaSsY10KVgtRWuwJSydAW1X+wI="
    ];
  };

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
            stdenv,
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
            dlopenDeps = [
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

            cargoLock = {
              lockFile = "${src}/Cargo.lock";
              outputHashes = {
                "cosmic-text-0.19.0" = "sha256-93zdZ04BRwQTKqsdwYtFOaQkOsTzp2Aq4VQhNwFE8cQ=";
                "cryoglyph-0.1.0" = "sha256-u8HGmlBas91ydaGuXp+RIq8cMvR1TQtEnmRj3BJiYyg=";
                "dpi-0.1.1" = "sha256-XoB5tbWXkynHe8s5ZSkQRbQb3Lmq+RPi2UtLqh53Q/M=";
                "iced-0.15.0-dev" = "sha256-E2glnDAdEHmnX3eius6cWm7eFo9l3PO7RgQDD42aJsA=";
              };
            };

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
              '';

            strictDeps = true;
            __structuredAttrs = true;
          };

        default = pkgs.callPackage bin { };
      in
      {
        packages.default = default;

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
          env.MPV_EXE = "${pkgs.mpv}/bin/mpv";

          packages = with pkgs; [
            rustfmt
            rust-analyzer

            mold
          ];
        };
      }
    );
}
