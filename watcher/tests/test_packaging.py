"""Verifie que les installeurs embarquent la coquille native `checkmate-ui`."""

from pathlib import Path

PACKAGING = Path(__file__).resolve().parents[1] / "packaging"


def test_l_archive_linux_copie_le_binaire_dans_le_venv():
    script = (PACKAGING / "build-linux.sh").read_text(encoding="utf-8")

    assert "rust/target/release/checkmate-ui" in script
    assert ".venv/bin/checkmate-ui" in script


def test_l_installateur_copie_le_binaire_dans_le_venv():
    script = (
        Path(__file__).resolve().parents[1] / "scripts" / "install-service.sh"
    ).read_text(encoding="utf-8")

    assert 'install -m 755 "$APP_DIR/checkmate-ui"' in script
    assert '"$APP_DIR/.venv/bin/checkmate-ui"' in script
