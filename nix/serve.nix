# `nix run .#serve -- [port]`: preview the exact built site locally.
{ pkgs, site }:
pkgs.writeShellScriptBin "serve-site" ''

  exec ${pkgs.python3}/bin/python3 - "''${1:-8139}" <<'EOF'
  import http.server, os, sys, urllib.parse

  SITE = os.environ.get("BORRIR_SITE") or "${site}"

  class Handler(http.server.SimpleHTTPRequestHandler):
      def translate_path(self, path):
          path = urllib.parse.urlparse(path).path
          if path == "/":
              path = "/index.html"
          return os.path.join(SITE, path.lstrip("/"))

      def end_headers(self):
          self.send_header("Cache-Control", "no-store")
          super().end_headers()

  http.server.SimpleHTTPRequestHandler.extensions_map[".js"] = "text/javascript"
  http.server.SimpleHTTPRequestHandler.extensions_map[".wasm"] = "application/wasm"
  port = int(sys.argv[1])
  print(f"serving borrIR on http://127.0.0.1:{port}/ (site={SITE})", flush=True)
  http.server.ThreadingHTTPServer(("", port), Handler).serve_forever()
  EOF
''
