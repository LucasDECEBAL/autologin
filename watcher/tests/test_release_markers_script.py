"""Verifie le script des marqueurs obligatoires de release."""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "check-release-markers.sh"

pytestmark = pytest.mark.skipif(
    sys.platform.startswith("win") or shutil.which("bash") is None,
    reason="bash indisponible",
)


def _run(root: Path, output: Path) -> subprocess.CompletedProcess[str]:
    environ = dict(os.environ, GITHUB_OUTPUT=str(output))
    return subprocess.run(
        ["bash", str(SCRIPT)],
        cwd=root,
        env=environ,
        capture_output=True,
        text=True,
        check=False,
    )


def _markers(root: Path, content: str) -> Path:
    directory = root / ".github"
    directory.mkdir(parents=True)
    (directory / "release-markers.txt").write_text(content, encoding="utf-8")
    return root


def test_marqueur_de_migration_declare_une_publication_manuelle(tmp_path):
    markers = (ROOT / ".github" / "release-markers.txt").read_text(
        encoding="utf-8"
    )
    assert "CHECKMATE-MIGRATION: 0" not in markers

    output = tmp_path / "github-output"
    result = _run(_markers(tmp_path / "depot", markers), output)

    assert result.returncode == 0
    assert "manual=true" in output.read_text(encoding="utf-8")


def test_marqueurs_a_zero_publient_automatiquement(tmp_path):
    content = "CHECKMATE-MIGRATION: 0\nCHECKMATE-REQUIRED: 0\n"
    output = tmp_path / "github-output"
    result = _run(_markers(tmp_path / "depot", content), output)

    assert result.returncode == 0
    assert "manual=false" in output.read_text(encoding="utf-8")


def test_marqueur_absent_echoue(tmp_path):
    content = "CHECKMATE-MIGRATION: 0\n"
    result = _run(_markers(tmp_path / "depot", content), tmp_path / "sortie")

    assert result.returncode != 0
    assert "CHECKMATE-MIGRATION et CHECKMATE-REQUIRED" in result.stdout
