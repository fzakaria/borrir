# `nix fmt`: one tree formatter covering Nix, Rust, JS, CSS, HTML, and Markdown.
{ pkgs }:
pkgs.nixfmt-tree.override {
  runtimeInputs = [
    pkgs.rustfmt
    pkgs.prettier
  ];
  settings = {
    formatter.rustfmt = {
      command = "rustfmt";
      options = [
        "--edition"
        "2024"
      ];
      includes = [ "*.rs" ];
    };
    formatter.prettier = {
      command = "prettier";
      options = [
        "--write"
        "--print-width"
        "100"
      ];
      includes = [
        "*.js"
        "*.css"
        "*.html"
      ];
    };
    formatter.prettier-markdown = {
      command = "prettier";
      options = [
        "--write"
        "--print-width"
        "80"
      ];
      includes = [ "*.md" ];
    };
  };
}
