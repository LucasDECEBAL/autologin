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
cp "$REPO/rust/crates/checkmate-ui/assets/fonts/Geist-OFL.txt" "$STAGE/"
cp "$REPO/rust/crates/checkmate-ui/assets/fonts/GeistMono-OFL.txt" "$STAGE/"
cp -a "$ROOT/docs" "$STAGE/"
cp "$NATIVE_UI" "$STAGE/checkmate-ui"
cp "$NATIVE_CLI" "$STAGE/checkmate"
install -m 644 "$ROOT/assets/checkmate.png" "$STAGE/checkmate.png"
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
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"
ICON_DIR="$DATA_DIR/icons/hicolor/256x256/apps"
DESKTOP_DIR="$DATA_DIR/applications"

mkdir -p "$BIN_DIR" "$CONFIG_DIR" "$ICON_DIR" "$DESKTOP_DIR"
install -m 755 "$ROOT/checkmate" "$BIN_DIR/checkmate"
install -m 755 "$ROOT/checkmate-ui" "$BIN_DIR/checkmate-ui"
install -m 644 "$ROOT/checkmate.png" "$ICON_DIR/checkmate.png"

# Plasma associe la fenetre a ce fichier par l'identifiant d'application
# (fr.checkmate.CheckMate), pas par son nom : le nom du fichier doit le
# reprendre, sinon la barre des taches affiche l'icone de secours du theme.
DESKTOP_FILE="$DESKTOP_DIR/fr.checkmate.CheckMate.desktop"
rm -f "$DESKTOP_DIR/checkmate.desktop"
cat > "$DESKTOP_FILE" <<DESKTOP
[Desktop Entry]
Type=Application
Name=CheckMate
Comment=Surveillance de l'emargement CESAR
Exec="$BIN_DIR/checkmate-ui"
Icon=checkmate
Terminal=false
Categories=Utility;
StartupNotify=true
StartupWMClass=fr.checkmate.CheckMate
DESKTOP
chmod 644 "$DESKTOP_FILE"

command -v update-desktop-database >/dev/null 2>&1 &&
    update-desktop-database "$DESKTOP_DIR" >/dev/null 2>&1 || true
command -v gtk-update-icon-cache >/dev/null 2>&1 &&
    gtk-update-icon-cache -f -t "$DATA_DIR/icons/hicolor" >/dev/null 2>&1 || true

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
