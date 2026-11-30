# `nix build .#site`: the static GitHub Pages bundle (`index.html`, `style.css`,
# hashed `js.<hash>/`, `vendor/viz.mjs`, and `pkg/borrir_wasm.wasm`).
{
  pkgs,
  wasm,
  vendor,
  commit ? "main",
}:
pkgs.runCommand "borrir-site" { } ''
  
    mkdir -p $out
    cp -r ${../site}/. $out/
    cp ${../docs/img/mark.svg} $out/mark.svg
    chmod -R u+w $out
    rm -rf $out/pkg $out/vendor
    cp -r ${wasm}/pkg $out/pkg
    cp -r ${vendor} $out/vendor
    chmod -R u+w $out/pkg $out/vendor
  
    # Stamp the Nix store path, git commit, and WASM content hash so deploys never
    # serve a stale cached .wasm alongside new JS.
    wasm_hash=$(sha256sum $out/pkg/borrir_wasm.wasm | cut -c1-12)
    substituteInPlace $out/js/wasm.js \
      --replace-fail 'pkg/borrir_wasm.wasm' "pkg/borrir_wasm.wasm?v=$wasm_hash"
    substituteInPlace $out/js/app.js \
      --replace-fail "__STORE_PATH__" "$out" \
      --replace-fail "__COMMIT__" "${commit}"
  
    # Content-hash the JS module tree and CSS so deploys never serve mismatched pairs.
    hash=$(find $out/js -type f | LC_ALL=C sort | xargs sha256sum | sha256sum | cut -c1-12)
    mv $out/js "$out/js.$hash"
    substituteInPlace $out/index.html --replace-fail 'js/app.js' "js.$hash/app.js"
  
    css=$(sha256sum $out/style.css | cut -c1-12)
    substituteInPlace $out/index.html --replace-fail '"style.css"' "\"style.css?v=$css\""
''
