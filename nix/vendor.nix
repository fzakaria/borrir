# Vendored browser dependencies, pinned by hash and served same-origin.
#
# @viz-js/viz is Graphviz compiled to WebAssembly as a self-contained ES module,
# used to render borrIR's CFG DOT output directly in the browser.
{ pkgs }:
let
  viz = pkgs.fetchurl {
    url = "https://registry.npmjs.org/@viz-js/viz/-/viz-3.11.0.tgz";
    sha256 = "0wcbmixdmp0j05g64946w197g88s1049pbv32lfrvgf5zf39pwa2";
  };
in
pkgs.runCommand "borrir-js-vendor" { } ''

  mkdir -p $out unpack
  tar -xzf ${viz} -C unpack
  cp unpack/package/lib/viz-standalone.mjs $out/viz.mjs
''
