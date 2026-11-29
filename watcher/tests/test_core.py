from __future__ import annotations

import json

from checkmate_watcher.cesar import is_success_confirmation, signal_key
from checkmate_watcher.state import StateStore


def test_signal_key_est_stable_et_sensible_au_cours():
    payload = {"action": "1234", "row": "Maths 10h", "label": "Signer"}
    assert signal_key(payload) == signal_key(dict(payload))
    autre = {"action": "5678", "row": "Maths 10h", "label": "Signer"}
    assert signal_key(payload) != signal_key(autre)


def test_signal_key_ignore_les_espaces_superflus():
    a = {"action": "", "row": "Maths   10h", "label": " Signer "}
    b = {"action": "", "row": "Maths 10h", "label": "Signer"}
    assert signal_key(a) == signal_key(b)


def test_is_success_confirmation():
    assert is_success_confirmation("Votre presence a bien ete prise en compte")
    assert is_success_confirmation("Présence enregistrée")
    assert not is_success_confirmation("Une erreur est survenue")


def test_state_deduplique_puis_expire(tmp_path):
    path = tmp_path / "state.json"
    store = StateStore(path, ttl=60)
    assert not store.seen("abc", now=1000)
    store.mark("abc", now=1000)
    assert store.seen("abc", now=1030)
    assert not store.seen("abc", now=1061)

    reloaded = StateStore(path, ttl=60)
    assert reloaded.seen("abc", now=1030)


def test_state_memorise_une_meta(tmp_path):
    path = tmp_path / "state.json"
    store = StateStore(path, ttl=60)
    store.set_meta("update_notified", "watcher-v0.2.0")
    assert store.get_meta("update_notified") == "watcher-v0.2.0"

    reloaded = StateStore(path, ttl=60)
    assert reloaded.get_meta("update_notified") == "watcher-v0.2.0"


def test_state_compteurs(tmp_path):
    path = tmp_path / "state.json"
    store = StateStore(path, ttl=60)
    assert store.counter("stats.starts") == 0
    store.increment("stats.starts")
    store.increment("stats.starts", 2)
    assert store.counter("stats.starts") == 3

    reloaded = StateStore(path, ttl=60)
    assert reloaded.counter("stats.starts") == 3


def test_state_ignore_un_fichier_corrompu(tmp_path):
    path = tmp_path / "state.json"
    path.write_text("pas du json", encoding="utf-8")
    store = StateStore(path, ttl=60)
    assert not store.seen("abc")
    store.mark("abc")
    assert path.is_file()


def test_state_conserve_les_cles_inconnues(tmp_path):
    path = tmp_path / "state.json"
    path.write_text(
        '{"signals": {}, "meta": {}, "future": {"version": 2}}',
        encoding="utf-8",
    )
    store = StateStore(path, ttl=60)
    store.set_meta("last_ok_at", "2026-11-16T10:00:00")

    reloaded = json.loads(path.read_text(encoding="utf-8"))
    assert reloaded["future"] == {"version": 2}
    assert reloaded["meta"]["last_ok_at"] == "2026-11-16T10:00:00"


def test_state_reprend_apres_redemarrage(tmp_path):
    path = tmp_path / "state.json"
    store = StateStore(path, ttl=3600)
    store.mark("2026-11-16#0", now=1000.0)
    store.mark_window("2026-11-16#0", now=1000.0, reason="absent")

    reloaded = StateStore(path, ttl=3600)
    assert reloaded.seen("2026-11-16#0", now=1000.0)
    assert reloaded.window_done("2026-11-16#0")
    assert reloaded.window_reason("2026-11-16#0") == "absent"
    assert not reloaded.seen("2026-11-16#0", now=1000.0 + 3601)
