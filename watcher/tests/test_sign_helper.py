"""Tests du helper de signature appele par la boucle Rust."""

from __future__ import annotations

import json
from types import SimpleNamespace

from checkmate_watcher import sign_helper


def fake_config():
    return SimpleNamespace(
        watcher=SimpleNamespace(headless=True),
        signature=SimpleNamespace(file="signature.json"),
    )


class FakeSignal:
    label = "Mathematiques"


class FakeSession:
    def __init__(self, config):
        self.config = config

    async def open(self, headless=None):
        return None

    async def check(self):
        return FakeSignal()

    async def sign(self, points):
        return "presence prise en compte"

    async def close(self):
        return None


def test_signature_seche_rend_un_json(tmp_path, monkeypatch):
    config = tmp_path / "config.toml"
    config.write_text("", encoding="utf-8")
    monkeypatch.setattr(sign_helper, "load_config", lambda path: fake_config())
    monkeypatch.setattr(sign_helper, "CesarSession", FakeSession)
    monkeypatch.setattr(sign_helper, "load_signature", lambda path: [{"x": 1}])

    code = sign_helper.main(["--config", str(config)])

    assert code == 0


def test_dry_run_ne_signe_pas(tmp_path, monkeypatch, capsys):
    config = tmp_path / "config.toml"
    monkeypatch.setattr(sign_helper, "load_config", lambda path: fake_config())
    monkeypatch.setattr(sign_helper, "CesarSession", FakeSession)

    code = sign_helper.main(["--config", str(config), "--dry-run"])

    payload = json.loads(capsys.readouterr().out.strip())
    assert code == 0
    assert payload == {"status": "dry_run", "label": "Mathematiques"}


def test_config_absente_rend_une_erreur(tmp_path, capsys):
    code = sign_helper.main(["--config", str(tmp_path / "absent.toml")])

    payload = json.loads(capsys.readouterr().out.strip())
    assert code == 1
    assert payload["status"] == "failed"
    assert payload["kind"] == "config"
