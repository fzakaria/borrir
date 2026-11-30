# `nix build .#wasm`: `borrir-wasm` compiled directly to `wasm32-unknown-unknown`
# and shrunk with `wasm-opt -Oz`. Zero external crates, no wasm-bindgen version lock.
{ pkgs }:
let
  inherit (pkgs) lib;
  fs = lib.fileset;
  version = lib.trim (lib.fileContents ../VERSION);
  src = fs.toSource {
    root = ../.;
    fileset = fs.unions [
      ../Cargo.toml
      ../Cargo.lock
      ../crates/borrir-core
      ../crates/borrir-wasm
    ];
  };
in
pkgs.runCommand "borrir-wasm-${version}"
  {
    nativeBuildInputs = [
      pkgs.cargo
      pkgs.rustc
      pkgs.lld
      pkgs.binaryen
    ];
  }
  ''

    cp -r ${src} work
    chmod -R u+w work
    cd work
    # Build only core + wasm (drop borrir-cli from workspace copy so it needs no libir/).
    substituteInPlace Cargo.toml --replace-fail '"crates/borrir-cli",' ""
    export CARGO_HOME="$TMPDIR/cargo"
    cargo build --offline --profile wasm --target wasm32-unknown-unknown -p borrir-wasm
    mkdir -p $out/pkg
    wasm-opt -Oz \
      --enable-bulk-memory \
      --enable-nontrapping-float-to-int \
      --enable-sign-ext \
      --enable-mutable-globals \
      target/wasm32-unknown-unknown/wasm/borrir_wasm.wasm \
      -o $out/pkg/borrir_wasm.wasm
  ''
