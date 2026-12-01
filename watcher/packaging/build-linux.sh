#!/usr/bin/env bash
# Construit l'archive Linux autonome : binaires Rust, licence et README.
# Aucun fichier Python n'est embarque ni requis a l'execution.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO="$(cd "$ROOT/.." && pwd)"
VERSION="${1:-$(tr -d '[:space:]' < "$REPO/VERSION")}"
NAME="CheckMate-linux-$VERSION"
STAGE="$ROOT/dist/$NAME"
NATIVE_UI="$REPO/rust/target/release/checkmate-ui"
NATIVE_CLI="$REPO/rust/target/release/checkmate"

for binary in "$NATIVE_UI" "$NATIVE_CLI"; do
    if [ ! -x "$binary" ]; then
        echo "$(basename "$binary") absent : $binary" >&2
        echo "Compile-le avant l'archive :" >&2
        echo "  cd rust && cargo build --release -p checkmate-cli --bin checkmate --bin checkmate-ui" >&2
        exit 1
    fi
done

rm -rf "$STAGE"
mkdir -p "$STAGE"

cp "$ROOT/README.md" "$ROOT/LICENSE" "$ROOT/config.example.toml" "$STAGE/"
cp -a "$ROOT/docs" "$STAGE/"
cp "$NATIVE_UI" "$STAGE/checkmate-ui"
cp "$NATIVE_CLI" "$STAGE/checkmate"
chmod 755 "$STAGE/checkmate" "$STAGE/checkmate-ui"

cat > "$STAGE/install.sh" <<'EOF'
#!/usr/bin/env bash
# Installe les binaires natifs, cree une configuration initiale et active le
# demarrage automatique. Aucun Python ni uv n'est requis.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/checkmate-watcher"
CONFIG="$CONFIG_DIR/config.toml"

mkdir -p "$BIN_DIR" "$CONFIG_DIR"
install -m 755 "$ROOT/checkmate" "$BIN_DIR/checkmate"
install -m 755 "$ROOT/checkmate-ui" "$BIN_DIR/checkmate-ui"

if [ ! -f "$CONFIG" ]; then
    install -m 600 "$ROOT/config.example.toml" "$CONFIG"
    echo "Configuration initiale : $CONFIG"
    echo "Renseigne tes identifiants puis lance :"
    echo "  checkmate-ui --setup"
fi

"$BIN_DIR/checkmate-ui" autostart enable \
    --executable "$BIN_DIR/checkmate" \
    --config "$CONFIG"

# `enable --now` ne redemarre pas une unite deja active : sans ce redemarrage,
# une installation par-dessus un service en cours laisse l'ancien binaire
# tourner, avec ses anciens correctifs.
"$BIN_DIR/checkmate-ui" autostart restart

echo "CheckMate installe dans $BIN_DIR"
echo "Configuration : $CONFIG"
EOF
chmod +x "$STAGE/install.sh"

if find "$STAGE" -name '*.py' -print -quit | grep -q .; then
    echo "Archive refusee : un fichier Python a ete embarque." >&2
    exit 1
fi

for binary in "$STAGE/checkmate" "$STAGE/checkmate-ui"; do
    if ! "$binary" --version >/dev/null 2>&1; then
        echo "$(basename "$binary") ne s'execute pas sur cette machine." >&2
        exit 1
    fi
done

ARCHIVE="$ROOT/dist/$NAME.tar.gz"
tar -C "$ROOT/dist" -czf "$ARCHIVE" "$NAME"

echo "Archive creee : $ARCHIVE"
echo "Tailles (octets) :"
for file in "$STAGE/checkmate" "$STAGE/checkmate-ui" "$ARCHIVE"; do
    printf '  %-14s %s\n' "$(basename "$file")" "$(stat -c %s "$file")"
done
