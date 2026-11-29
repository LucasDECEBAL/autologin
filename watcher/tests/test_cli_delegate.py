"""Delegation de la boucle Python vers le binaire Rust."""

from __future__ import annotations

from pathlib import Path
from types import SimpleNamespace

from checkmate_watcher import cli


def _args(**values):
    defaults = {
        "config": "/tmp/config.toml",
        "once": False,
        "dry_run": False,
        "auto": False,
        "verbose": False,
    }
    return SimpleNamespace(**{**defaults, **values})


def test_delegation_desactivee(monkeypatch):
    monkeypatch.setenv("CHECKMATE_NO_RUST", "1")
    assert cli._delegate_run(_args()) is None


def test_binaire_absent(monkeypatch):
    monkeypatch.delenv("CHECKMATE_NO_RUST", raising=False)
    monkeypatch.setenv("CHECKMATE_BIN", "/introuvable/checkmate")
    monkeypatch.setattr(cli.shutil, "which", lambda name: None)
    assert cli._delegate_run(_args()) is None


def test_commande_transmet_les_drapeaux():
    command = cli._rust_command(
        "/opt/checkmate",
        _args(once=True, dry_run=True, auto=True, verbose=True),
    )
    assert command == [
        "/opt/checkmate",
        "run",
        "--config",
        str(Path("/tmp/config.toml").expanduser()),
        "--once",
        "--dry-run",
        "--auto",
        "--verbose",
    ]


def test_binaire_voisin_de_l_interpreteur(monkeypatch, tmp_path):
    name = "checkmate.exe" if cli.os.name == "nt" else "checkmate"
    binary = tmp_path / name
    binary.write_text("", encoding="utf-8")
    monkeypatch.delenv("CHECKMATE_BIN", raising=False)
    monkeypatch.setattr(cli.sys, "executable", str(tmp_path / "python"))
    monkeypatch.setattr(cli.shutil, "which", lambda name: None)
    assert cli._rust_binary() == str(binary)


def test_binaire_surcharge(monkeypatch, tmp_path):
    binary = tmp_path / "checkmate"
    binary.write_text("", encoding="utf-8")
    monkeypatch.setenv("CHECKMATE_BIN", str(binary))
    assert cli._rust_binary() == str(binary)
