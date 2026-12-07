from __future__ import annotations

import pytest

from checkmate_watcher.release_channel import channel_for_tag, main


def test_tag_beta():
    channel = channel_for_tag("watcher-v1.0.0-beta.1")
    assert channel.name == "beta"
    assert channel.expected_branch == "beta"
    assert channel.prerelease is True
    assert channel.family == "rust"


def test_tag_stable():
    channel = channel_for_tag("watcher-v1.0.0")
    assert channel.name == "stable"
    assert channel.expected_branch == "main"
    assert channel.prerelease is False
    assert channel.family == "rust"


def test_version_0x_reste_en_python():
    stable = channel_for_tag("watcher-v0.7.0")
    beta = channel_for_tag("watcher-v0.7.0-beta.2")
    assert stable.family == "python"
    assert beta.family == "python"


def test_version_1x_passe_en_rust():
    assert channel_for_tag("watcher-v1.0.0").family == "rust"
    assert channel_for_tag("watcher-v1.2.3-beta.4").family == "rust"


def test_tag_hors_prefixe_refuse():
    with pytest.raises(ValueError):
        channel_for_tag("v0.6.0")


def test_tag_illisible_refuse():
    with pytest.raises(ValueError):
        channel_for_tag("watcher-")


def test_tag_release_candidate():
    channel = channel_for_tag("watcher-v1.0.0-rc.1")
    assert channel.name == "beta"
    assert channel.expected_branch == "beta"
    assert channel.prerelease is True
    assert channel.version == "1.0.0"
    assert channel.family == "rust"


def test_suffixe_inconnu_refuse():
    with pytest.raises(ValueError):
        channel_for_tag("watcher-v0.6.0-alpha.1")
    with pytest.raises(ValueError):
        channel_for_tag("watcher-v0.6.0-rc")


def _sortie_pour_tag(capsys, tag):
    assert main([tag]) == 0
    return capsys.readouterr().out


def _assert_lignes(out, channel, branch, version, prerelease, family):
    assert f"channel={channel}" in out
    assert f"branch={branch}" in out
    assert f"version={version}" in out
    assert f"prerelease={prerelease}" in out
    assert f"family={family}" in out


def test_sortie_github(capsys):
    tag = "watcher-v0.7.0-beta.2"
    _assert_lignes(
        _sortie_pour_tag(capsys, tag),
        "beta",
        "beta",
        "0.7.0",
        "true",
        "python",
    )
    tag = "watcher-v1.0.0-beta.2"
    _assert_lignes(
        _sortie_pour_tag(capsys, tag), "beta", "beta", "1.0.0", "true", "rust"
    )
    tag = "watcher-v1.0.0-rc.1"
    _assert_lignes(
        _sortie_pour_tag(capsys, tag), "beta", "beta", "1.0.0", "true", "rust"
    )
    tag = "watcher-v1.0.0"
    _assert_lignes(
        _sortie_pour_tag(capsys, tag),
        "stable",
        "main",
        "1.0.0",
        "false",
        "rust",
    )


def test_tag_invalide_retourne_une_erreur(capsys):
    assert main(["pas-un-tag"]) == 1
    assert "erreur" in capsys.readouterr().err
    assert main([]) == 2
