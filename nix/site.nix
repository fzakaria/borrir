# `nix build .#site`: the static GitHub Pages bundle (`index.html`, `style.css`,
# hashed `js.<hash>/`, and `pkg/borrir_wasm.wasm`).
{ pkgs, wasm }:
pkgs.runCommand "borrir-site" { } ''
  mkdir -p $out
  cp -r ${../site}/. $out/
  chmod -R u+w $out
  rm -rf $out/pkg
  cp -r ${wasm}/pkg $out/pkg
  chmod -R u+w $out/pkg

  # Content-hash the JS module tree and CSS so deploys never serve mismatched pairs.
  hash=$(find $out/js -type f | LC_ALL=C sort | xargs sha256sum | sha256sum | cut -c1-12)
  mv $out/js "$out/js.$hash"
  substituteInPlace $out/index.html --replace-fail 'js/app.js' "js.$hash/app.js"

  css=$(sha256sum $out/style.css | cut -c1-12)
  substituteInPlace $out/index.html --replace-fail '"style.css"' "\"style.css?v=$css\""
''
