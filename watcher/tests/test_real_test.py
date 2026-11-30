"""Preparation du test de signature sur un compte reel."""

from __future__ import annotations

import os
import tomllib
from pathlib import Path

import pytest

from checkmate_watcher.real_test import (
    Prepared,
    RealTestError,
    binary,
    prepare,
    remove_secret_config,
    summary,
)


def write_config(directory: Path, *, password: str | None = "secret") -> Path:
    lines = [
        "[cesar]",
        'base_url = "https://cesar.example.fr"',
        'username = "demo"',
    ]
    if password is not None:
        lines.append(f'password = "{password}"')
    lines.extend(
        [
            "",
            "[signature]",
            f'file = "{directory / "signature.json"}"',
            "",
            "[schedule]",
            "enabled = true",
            'days = ["mon"]',
            'windows = ["09:00-10:00"]',
        ]
    )
    path = directory / "config.toml"
    path.write_text("\n".join(lines), encoding="utf-8")
    return path


def test_prepare_isole_et_force_la_confirmation(tmp_path: Path) -> None:
    source = write_config(tmp_path)
    signature = tmp_path / "signature.json"
    signature.write_text('[{"x":0,"y":0},{"x":10,"y":10}]', encoding="utf-8")
    prepared = prepare(source, tmp_path / "test")
    data = tomllib.loads(prepared.config.read_text(encoding="utf-8"))
    assert data["watcher"]["headless"] is False
    assert data["watcher"]["auto_sign"] is False
    assert data["watcher"]["state_file"] == str(
        tmp_path / "test" / "state.json"
    )
    assert data["updates"]["enabled"] is False
    assert data["analytics"]["enabled"] is False
    assert data["notifications"]["enabled"] is True
    assert data["schedule"]["enabled"] is True
    assert data["schedule"]["windows"] == ["09:00-10:00"]
    assert data["cesar"]["password"] == "secret"
    if os.name == "posix":
        assert prepared.config.stat().st_mode & 0o777 == 0o600
        assert prepared.directory.stat().st_mode & 0o777 == 0o700
    assert prepared.inline_password is True


def test_summary_ne_divulgue_aucun_mot_de_passe(tmp_path: Path) -> None:
    source = write_config(tmp_path)
    prepared = prepare(source, tmp_path / "test")
    text = summary(prepared)
    assert "secret" not in text
    assert "confirmation obligatoire" in text


def test_supprime_la_configuration_avec_mot_de_passe(tmp_path: Path) -> None:
    source = write_config(tmp_path)
    prepared = prepare(source, tmp_path / "test")
    remove_secret_config(prepared)
    assert not prepared.config.exists()
    assert prepared.directory.exists()


def test_garde_la_configuration_sans_mot_de_passe(tmp_path: Path) -> None:
    source = write_config(tmp_path, password=None)
    prepared = prepare(source, tmp_path / "test")
    assert prepared.inline_password is False
    remove_secret_config(prepared)
    assert prepared.config.exists()


def test_binary_refuse_un_chemin_absent() -> None:
    with pytest.raises(RealTestError):
        binary("/tmp/checkmate-absent")


def test_binary_accepte_un_chemin_explicite(tmp_path: Path) -> None:
    executable = tmp_path / "checkmate"
    executable.write_text("#!/bin/sh\n", encoding="utf-8")
    assert binary(str(executable)) == executable


def test_prepared_porte_les_chemins(tmp_path: Path) -> None:
    source = write_config(tmp_path)
    prepared = prepare(source, tmp_path / "test")
    assert isinstance(prepared, Prepared)
    assert prepared.signature == tmp_path / "signature.json"
    assert prepared.diagnostics.name == "diagnostics"
