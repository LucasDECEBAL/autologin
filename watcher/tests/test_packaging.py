"""Verifie que les paquets publies livrent les binaires Rust sans Python."""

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
    assert "autostart restart" in script


def test_l_installateur_windows_livre_les_deux_binaires():
    script = (PACKAGING / "checkmate.iss").read_text(encoding="utf-8")

    assert "checkmate.exe" in script
    assert "checkmate-ui.exe" in script
    assert "autostart enable" in script
    assert "checkmate.ico" in script
    assert 'Source: "..\\dist\\CheckMate\\checkmate.exe"' in script


def test_l_installateur_windows_desinstalle_autostart_et_processus():
    script = (PACKAGING / "checkmate.iss").read_text(encoding="utf-8")

    assert "/IM checkmate.exe" in script
    assert "/IM checkmate-ui.exe" in script
    assert "DeleteRunKey" in script
    assert "DeleteOldTask" in script


def test_l_installateur_windows_nettoie_l_ancien_bundle():
    script = (PACKAGING / "checkmate.iss").read_text(encoding="utf-8")

    assert "[InstallDelete]" in script
    assert "{app}\\_internal" in script
    assert "(CurStep = ssDone) and WizardSilent" in script


def test_le_script_windows_compile_les_deux_binaires():
    script = (PACKAGING / "build-windows.ps1").read_text(encoding="utf-8")

    assert "--bin checkmate" in script
    assert "--bin checkmate-ui" in script
    assert "pyinstaller" not in script.lower()
    assert "VERSION" in script
    assert "$entry.Source" in script
    assert "$entry.Dest" in script


def test_le_script_windows_verifie_installation_et_desinstallation():
    script = (PACKAGING / "verify-installer.ps1").read_text(encoding="utf-8")

    assert "/VERYSILENT" in script
    assert "checkmate.exe" in script
    assert "unins000.exe" in script
    assert "CurrentVersion\\Run" in script
    assert "Get-Process" in script
    assert "_internal" in script


def test_l_installateur_python_reste_disponible_pour_la_transition():
    script = (
        Path(__file__).resolve().parents[1] / "scripts" / "install-service.sh"
    ).read_text(encoding="utf-8")

    assert 'install -m 755 "$APP_DIR/checkmate-ui"' in script
    assert '"$APP_DIR/.venv/bin/checkmate-ui"' in script


def test_l_archive_linux_embarque_l_icone():
    script = (PACKAGING / "build-linux.sh").read_text(encoding="utf-8")

    assert (
        'install -m 644 "$ROOT/assets/checkmate.png" "$STAGE/checkmate.png"'
        in script
    )


def test_l_installateur_linux_cree_l_entree_desktop():
    script = (PACKAGING / "build-linux.sh").read_text(encoding="utf-8")

    assert "fr.checkmate.CheckMate.desktop" in script
    assert "StartupWMClass=fr.checkmate.CheckMate" in script
    assert 'rm -f "$DESKTOP_DIR/checkmate.desktop"' in script
    assert 'Exec="$BIN_DIR/checkmate-ui"' in script


def test_l_entree_desktop_reprend_l_identifiant_de_l_application():
    script = (
        Path(__file__).resolve().parents[1] / "scripts" / "install-service.sh"
    ).read_text(encoding="utf-8")

    assert "fr.checkmate.CheckMate.desktop" in script
    assert "StartupWMClass=fr.checkmate.CheckMate" in script


def test_l_installation_retire_l_ancienne_entree_desktop():
    script = (
        Path(__file__).resolve().parents[1] / "scripts" / "install-service.sh"
    ).read_text(encoding="utf-8")

    assert 'rm -f "$DESKTOP_DIR/checkmate.desktop"' in script
