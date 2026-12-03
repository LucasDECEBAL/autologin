"""Lancement de la coquille native GPUI.

Le binaire `checkmate-ui` est livre avec l'application. Il lit lui-meme
`runtime.json` et ne prend aucun argument obligatoire. Ce module le localise
et le lance ; si le binaire manque, l'appelant retombe sur la fenetre pywebview
puis le navigateur.

Le repli protege d'un paquet incomplet, ce n'est pas un drapeau opt-in : une
beta T1 publiee sans `checkmate-ui` est un paquet casse.
"""

from __future__ import annotations

import logging
import os
import shutil
import subprocess
import sys
from pathlib import Path

logger = logging.getLogger(__name__)

BINARY_ENV = "CHECKMATE_UI_BINARY"


def binary_name() -> str:
    return (
        "checkmate-ui.exe"
        if sys.platform.startswith("win")
        else "checkmate-ui"
    )


def _repository_root() -> Path:
    return Path(__file__).resolve().parents[3]


def candidates() -> list[Path]:
    """Emplacements essayes, dans l'ordre de priorite."""
    found: list[Path] = []
    override = os.environ.get(BINARY_ENV)
    if override:
        found.append(Path(override).expanduser())
    # `sys.executable` peut etre un lien vers l'interpreteur systeme dans un
    # venv : on garde le chemin du venv, sans le resoudre.
    executable = Path(sys.executable)
    found.append(executable.parent / binary_name())
    # PyInstaller 6 range les binaires dans `_internal` pour un bundle onedir.
    found.append(executable.parent / "_internal" / binary_name())
    bundle = getattr(sys, "_MEIPASS", None)
    if bundle:
        found.append(Path(bundle) / binary_name())
    root = _repository_root() / "rust" / "target"
    found.extend(
        [root / profile / binary_name() for profile in ("release", "debug")]
    )
    on_path = shutil.which(binary_name())
    if on_path:
        found.append(Path(on_path))
    return found


def locate() -> Path | None:
    """Premier binaire existant, ou None."""
    for candidate in candidates():
        if candidate.is_file():
            return candidate
    return None


def available() -> bool:
    return locate() is not None



def _ensure_graphical_env() -> None:
    """Recupere DISPLAY/WAYLAND_DISPLAY manquants depuis systemd --user."""
    if os.environ.get("DISPLAY") and os.environ.get("WAYLAND_DISPLAY"):
        return
    systemctl = shutil.which("systemctl")
    if not systemctl:
        return
    try:
        result = subprocess.run(
            [systemctl, "--user", "show-environment"],
            check=False,
            capture_output=True,
            text=True,
            timeout=5,
        )
    except (OSError, subprocess.SubprocessError):
        return
    if result.returncode != 0:
        return
    for line in result.stdout.splitlines():
        if "=" not in line:
            continue
        key, _, value = line.partition("=")
        if key not in {
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "XDG_CURRENT_DESKTOP",
            "DBUS_SESSION_BUS_ADDRESS",
            "XDG_RUNTIME_DIR",
        }:
            continue
        if not os.environ.get(key):
            os.environ[key] = value


def _spawn(binary: Path, args: tuple[str, ...]) -> subprocess.Popen | None:
    _ensure_graphical_env()
    command = [str(binary), *args]
    options: dict[str, object] = {
        "stdin": subprocess.DEVNULL,
        "stdout": subprocess.DEVNULL,
        "stderr": subprocess.DEVNULL,
        "close_fds": True,
    }
    if sys.platform.startswith("win"):
        options["creationflags"] = 0x00000008
    else:
        options["start_new_session"] = True
    try:
        return subprocess.Popen(command, **options)
    except OSError as exc:
        logger.warning("lancement de %s impossible : %s", binary, exc)
        return None


def spawn(*args: str) -> subprocess.Popen | None:
    """Lance le binaire et rend le processus, ou None s'il est absent."""
    binary = locate()
    if binary is None:
        logger.debug("coquille native absente")
        return None
    return _spawn(binary, args)


def launch(*args: str) -> bool:
    """Lance le binaire s'il est present."""
    return spawn(*args) is not None


def run(*args: str, timeout: int = 30) -> subprocess.CompletedProcess | None:
    """Execute le binaire et capture sa sortie, pour un resultat synchrone."""
    _ensure_graphical_env()
    binary = locate()
    if binary is None:
        logger.debug("coquille native absente")
        return None
    try:
        return subprocess.run(
            [str(binary), *args],
            check=False,
            capture_output=True,
            text=True,
            timeout=timeout,
        )
    except (OSError, subprocess.SubprocessError) as exc:
        logger.warning("execution de %s impossible : %s", binary, exc)
        return None


def open_dashboard() -> bool:
    """Ouvre le tableau de bord natif."""
    return launch()


def open_setup() -> bool:
    """Ouvre l'assistant natif sur un serveur d'onboarding deja demarre."""
    return launch("--setup")
