# `nix build .#borrir`: the CLI, wrapped with the LLVM bitcode & linker
# tools it shells out to (`llvm-as`, `llvm-dis`, `llvm-link`, `opt`, `llc`, `ld.lld`).
{ pkgs }:
let
  inherit (pkgs) lib;
  fs = lib.fileset;
  version = lib.trim (lib.fileContents ../VERSION);
in
pkgs.rustPlatform.buildRustPackage {
  pname = "borrir";
  inherit version;

  src = fs.toSource {
    root = ../.;
    fileset = fs.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../VERSION
      ../crates
      ../libir
    ];
  };

  cargoLock.lockFile = ../Cargo.lock;
  cargoBuildFlags = [
    "-p"
    "borrir-cli"
  ];
  cargoTestFlags = [
    "-p"
    "borrir-core"
    "-p"
    "borrir-cli"
  ];

  nativeBuildInputs = [ pkgs.makeWrapper ];

  postFixup = ''

    wrapProgram $out/bin/borrir \
      --prefix PATH : ${
        lib.makeBinPath [
          pkgs.llvmPackages.llvm
          pkgs.llvmPackages.lld
        ]
      }
  '';

  meta = {
    description = "Borrow checker, zero-libc stdlib, and bitcode package manager for LLVM IR";
    license = lib.licenses.mit;
    mainProgram = "borrir";
  };
}
