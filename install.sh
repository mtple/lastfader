#!/bin/sh
# Installs the `lastfader` command for one user. No admin password needed.
#
#   curl -fsSL https://raw.githubusercontent.com/mtple/lastfader/main/install.sh | sh
#
# It goes in ~/.local/bin, or wherever LASTFADER_BIN says.
set -eu

main() {
  repo="https://github.com/mtple/lastfader"
  bin="${LASTFADER_BIN:-$HOME/.local/bin}"
  temp="$(mktemp -d)"
  trap 'rm -rf "$temp"' EXIT

  if [ -n "${LASTFADER_ARCHIVE:-}" ]; then
    # Someone who built it themselves.
    cp "$LASTFADER_ARCHIVE" "$temp/lastfader.tar.gz"
  else
    case "$(uname -s) $(uname -m)" in
      Darwin\ *) file="lastfader-macos.tar.gz" ;;
      Linux\ x86_64 | Linux\ amd64) file="lastfader-linux-x86_64.tar.gz" ;;
      *) file="" ;;
    esac
    from="$repo/releases/latest/download/$file"
    if [ -n "$file" ] && curl -fsSL "$from" -o "$temp/lastfader.tar.gz" 2>/dev/null; then
      curl -fsSL "$from.sha256" -o "$temp/expected" || stop "The download has no checksum, so I stopped."
      expected="$(cut -d ' ' -f 1 "$temp/expected")"
      [ -n "$expected" ] && [ "$expected" = "$(checksum "$temp/lastfader.tar.gz")" ] ||
        stop "The download doesn't match its checksum, so I stopped. Try again."
    elif command -v cargo >/dev/null 2>&1; then
      echo "There's no ready-made download for this computer yet. Building it takes a few minutes."
      cargo install --quiet --locked --force --git "$repo" --root "$temp/built" lastfader-cli
      tar -czf "$temp/lastfader.tar.gz" -C "$temp/built/bin" lastfader
    else
      stop "There's no ready-made download for this computer yet. Install Rust from https://rustup.rs, then run this again."
    fi
  fi

  tar -xzf "$temp/lastfader.tar.gz" -C "$temp" lastfader
  "$temp/lastfader" --version >/dev/null || stop "It doesn't run on this computer, so I didn't install it."
  mkdir -p "$bin"
  # Moving it into place keeps a copy that's running from breaking.
  cp "$temp/lastfader" "$bin/.lastfader.new"
  chmod 755 "$bin/.lastfader.new"
  mv -f "$bin/.lastfader.new" "$bin/lastfader"

  echo "Installed $("$bin/lastfader" --version) in $bin"
  case ":$PATH:" in
    *":$bin:"*) ;;
    *) echo "To run it by name, add this line to ~/.zshrc or ~/.bashrc: export PATH=\"$bin:\$PATH\"" ;;
  esac
  echo "To teach Claude Code to use it: \"$bin/lastfader\" skill --install"
  echo "To teach Hermes: \"$bin/lastfader\" skill --install ~/.hermes/skills"
}

checksum() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d ' ' -f 1
}

stop() {
  echo "$1" >&2
  exit 1
}

# At the end, so a download that's cut short does nothing.
main
