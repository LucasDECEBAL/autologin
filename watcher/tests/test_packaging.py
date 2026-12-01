"""Verifie que l'archive Linux livre les binaires Rust sans Python."""

from pathlib import Path

PACKAGING = Path(__file__).resolve().parents[1] / "packaging"


def test_l_archive_linux_livre_les_binaires_rust():
    script = (PACKAGING / "build-linux.sh").read_text(encoding="utf-8")

    assert "rust/target/release/checkmate-ui" in script
    assert "rust/target/release/checkmate" in script
    assert 'cp "$NATIVE_CLI" "$STAGE/checkmate"' in script
    assert "LICENSE" in script
    assert "README.md" in script
    assert "find \"$STAGE\" -name '*.py'" in script
    assert "stat -c %s" in script


def test_l_archive_linux_refuse_python_et_active_l_autostart():
    script = (PACKAGING / "build-linux.sh").read_text(encoding="utf-8")

    assert "uv sync" not in script
    assert "command -v uv" not in script
    assert ".venv" not in script
    assert "autostart enable" in script


def test_l_installateur_python_reste_disponible_pour_la_transition():
    script = (
        Path(__file__).resolve().parents[1] / "scripts" / "install-service.sh"
    ).read_text(encoding="utf-8")

    assert 'install -m 755 "$APP_DIR/checkmate-ui"' in script
    assert '"$APP_DIR/.venv/bin/checkmate-ui"' in script
