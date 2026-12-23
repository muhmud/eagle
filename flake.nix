{
  description = "eagle: report on your data";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    crane.url = "github:ipetkov/crane";
    # hawk's source, which Cargo.toml reads at ../hawk. Build against a local checkout
    # with `nix build --override-input hawk path:/path/to/hawk`.
    # NOTE: hawk's eagle branch holds the embedding API eagle uses. Move to master once merged.
    hawk = {
      url = "github:muhmud/hawk/eagle";
      flake = false;
    };
  };

  outputs = { self, nixpkgs, crane, hawk }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
      build = pkgs:
        let
          craneLib = crane.mkLib pkgs;
          # eagle beside hawk, as Cargo.toml expects them: eagle/ and hawk/.
          src = pkgs.runCommand "eagle-source" { } ''
            mkdir -p $out
            cp -r ${pkgs.lib.cleanSource ./.} $out/eagle
            cp -r ${hawk} $out/hawk
          '';
          common = {
            inherit src;
            cargoToml = ./Cargo.toml;
            cargoLock = ./Cargo.lock;
            # Cargo runs in eagle/, the crate the build is of.
            postUnpack = ''
              cd $sourceRoot/eagle
              sourceRoot="."
            '';
            strictDeps = true;
            # zstd-sys and libsqlite3-sys link the system libraries, found through pkg-config.
            nativeBuildInputs = [ pkgs.pkg-config ];
            buildInputs = [ pkgs.sqlite pkgs.zstd ];
          };
          # The dependencies alone, hawk among them, built once and reused while only
          # eagle's code changes.
          # NOTE: `mkDummySrc()` empties every Rust file, so hawk's patched crates in
          # hawk/vendor/ are put back whole; see hawk's vendor/README.md.
          cargoArtifacts = craneLib.buildDepsOnly (builtins.removeAttrs common [ "src" ] // {
            dummySrc = craneLib.mkDummySrc {
              inherit src;
              extraDummyScript = ''
                rm -rf $out/hawk/vendor
                cp -r ${hawk}/vendor $out/hawk/vendor
              '';
            };
          });
        in
        craneLib.buildPackage (common // {
          inherit cargoArtifacts;
          meta = {
            description = "Serve reports on your data, written in Lua and run by hawk";
            license = pkgs.lib.licenses.asl20;
            mainProgram = "eagle";
          };
        });
    in
    {
      packages = forAllSystems (pkgs: rec {
        eagle = build pkgs;
        default = eagle;
      });

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ self.packages.${pkgs.stdenv.hostPlatform.system}.eagle ];
          packages = with pkgs; [ cargo rustc clippy rustfmt rust-analyzer ];
        };
      });
    };
}
