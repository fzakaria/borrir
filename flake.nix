{
  description = "A borrow checker, zero-libc stdlib, and bitcode package manager for raw LLVM IR";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  # Wiring only. Everything this repository builds lives in its own file
  # under nix/, so a flake output here is one line and its definition is one
  # file over there.
  outputs =
    { self, nixpkgs }:
    let
      # libir emits x86_64 Linux syscalls directly; the checker and static
      # site build on aarch64 too.
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f system);

      # The git commit stamped into GitHub source links on the static site.
      commit = self.rev or "main";

      app = program: {
        type = "app";
        program = pkgs-program program;
      };
      pkgs-program = drv: "${drv}/bin/${drv.meta.mainProgram or drv.pname}";
    in
    {
      packages = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        rec {
          # the CLI with llvm-as, llvm-dis, llvm-link, opt, llc and ld.lld wrapped on PATH
          borrir = import ./nix/package.nix { inherit pkgs; };
          default = borrir;

          # borrir-core compiled to wasm32-unknown-unknown and shrunk with wasm-opt
          wasm = import ./nix/wasm.nix { inherit pkgs; };

          # pinned browser dependencies (Graphviz WASM via @viz-js/viz)
          vendor = import ./nix/vendor.nix { inherit pkgs; };

          # the static playground & docs site that pages.yml deploys
          site = import ./nix/site.nix {
            inherit
              pkgs
              wasm
              vendor
              commit
              ;
          };
        }
      );

      apps = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          packages = self.packages.${system};
        in
        {
          default = app packages.borrir;
          borrir = app packages.borrir;
          serve = {
            type = "app";
            program = "${
              import ./nix/serve.nix {
                inherit pkgs;
                inherit (packages) site;
              }
            }/bin/serve-site";
          };
        }
      );

      checks = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          packages = self.packages.${system};
        in
        import ./nix/checks.nix {
          inherit pkgs self system;
          inherit (packages) borrir wasm site;
        }
      );

      formatter = forAllSystems (
        system: import ./nix/formatter.nix { pkgs = nixpkgs.legacyPackages.${system}; }
      );

      devShells = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.mkShell {
            packages = [
              pkgs.cargo
              pkgs.rustc
              pkgs.clippy
              pkgs.rustfmt
              pkgs.llvmPackages.llvm
              pkgs.llvmPackages.lld
              pkgs.binaryen
              pkgs.nodejs
              pkgs.prettier
            ];
          };
        }
      );
    };
}
