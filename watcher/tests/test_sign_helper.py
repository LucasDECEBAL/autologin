"""Tests du helper de signature appele par la boucle Rust."""

from __future__ import annotations

import json
from types import SimpleNamespace
from typing import ClassVar

import pytest

from checkmate_watcher import sign_helper


def fake_config(*, visible_on_sign=False, headless=True):
    return SimpleNamespace(
        watcher=SimpleNamespace(
            headless=headless, visible_on_sign=visible_on_sign
        ),
        signature=SimpleNamespace(file="signature.json"),
    )


class FakeSignal:
    label = "Mathematiques"


class FakeSession:
    instances: ClassVar[list] = []

    def __init__(self, config):
        self.config = config
        self.opened_headless = None
        self.switches = []
        self.signed = False
        self.closed = False
        FakeSession.instances.append(self)

    async def open(self, headless=None):
        self.opened_headless = headless

    async def switch_headless(self, headless):
        self.switches.append(headless)

    async def check(self):
        return FakeSignal()

    async def sign(self, points):
        self.signed = True
        return "presence prise en compte"

    async def close(self):
        self.closed = True


@pytest.fixture(autouse=True)
def _clear_sessions():
    FakeSession.instances.clear()
    yield


def _prepare(monkeypatch, **config):
    monkeypatch.setattr(
        sign_helper, "load_config", lambda path: fake_config(**config)
    )
    monkeypatch.setattr(sign_helper, "CesarSession", FakeSession)
    monkeypatch.setattr(sign_helper, "load_signature", lambda path: [{"x": 1}])
    monkeypatch.setattr(sign_helper, "CONFIRMATION_VISIBLE_SECONDS", 0)


def test_signature_seche_rend_un_json(tmp_path, monkeypatch):
    config = tmp_path / "config.toml"
    config.write_text("", encoding="utf-8")
    _prepare(monkeypatch)

    code = sign_helper.main(["--config", str(config)])

    assert code == 0


def test_dry_run_ne_signe_pas(tmp_path, monkeypatch, capsys):
    config = tmp_path / "config.toml"
    _prepare(monkeypatch)

    code = sign_helper.main(["--config", str(config), "--dry-run"])

    payload = json.loads(capsys.readouterr().out.strip())
    assert code == 0
    assert payload == {"status": "dry_run", "label": "Mathematiques"}
    assert FakeSession.instances[-1].switches == []


def test_visible_on_sign_rouvre_le_navigateur(tmp_path, monkeypatch):
    config = tmp_path / "config.toml"
    _prepare(monkeypatch, visible_on_sign=True)

    code = sign_helper.main(["--config", str(config)])

    session = FakeSession.instances[-1]
    assert code == 0
    assert session.opened_headless is True
    assert session.switches == [False]
    assert session.signed is True
    assert session.closed is True


def test_visible_on_sign_faux_garde_le_mode_configure(tmp_path, monkeypatch):
    config = tmp_path / "config.toml"
    _prepare(monkeypatch, visible_on_sign=False, headless=False)

    code = sign_helper.main(["--config", str(config)])

    session = FakeSession.instances[-1]
    assert code == 0
    assert session.opened_headless is False
    assert session.switches == []
    assert session.signed is True


def test_emargement_disparu_a_la_reouverture(tmp_path, monkeypatch, capsys):
    class Disparu(FakeSession):
        async def check(self):
            if self.switches:
                return None
            return FakeSignal()

    config = tmp_path / "config.toml"
    _prepare(monkeypatch, visible_on_sign=True)
    monkeypatch.setattr(sign_helper, "CesarSession", Disparu)

    code = sign_helper.main(["--config", str(config)])

    payload = json.loads(capsys.readouterr().out.strip())
    assert code == 1
    assert payload["status"] == "failed"
    assert "introuvable" in payload["message"]
    assert Disparu.instances[-1].closed is True


def test_config_absente_rend_une_erreur(tmp_path, capsys):
    code = sign_helper.main(["--config", str(tmp_path / "absent.toml")])

    payload = json.loads(capsys.readouterr().out.strip())
    assert code == 1
    assert payload["status"] == "failed"
    assert payload["kind"] == "config"
