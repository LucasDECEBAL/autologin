"""Prepare une signature controlee sur un compte CESAR reel.

Le script ne signe jamais tout seul : il fabrique une configuration de test
derivee de la configuration reelle, force le navigateur visible et la
confirmation, isole l'etat et desactive mises a jour et statistiques. Sans
``--yes``, il se contente d'afficher la commande.

Usage :

    uv run python -m checkmate_watcher.real_test --config ~/.config/checkmate-watcher/config.toml
    uv run python -m checkmate_watcher.real_test --config ... --yes
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
import tomllib
from dataclasses import dataclass
from pathlib import Path

import tomli_w

from . import paths
from .config import config_to_dict, expand_path, load_config


class RealTestError(Exception):
    """Preparation impossible."""


@dataclass(frozen=True)
class Prepared:
    directory: Path
    config: Path
    state: Path
    profile: Path
    cookies: Path
    signature: Path
    diagnostics: Path
    log: Path
    inline_password: bool


def prepare(config_path: Path, workdir: Path | None = None) -> Prepared:
    """Ecrit une configuration de test isolee, sans toucher a l'originale."""
    source = expand_path(str(config_path))
    if not source.is_file():
        raise RealTestError(f"configuration introuvable : {source}")
    raw = tomllib.loads(source.read_text(encoding="utf-8"))
    config = load_config(source, require_password=False)
    directory = workdir or Path(
        tempfile.mkdtemp(prefix="checkmate-test-reel-")
    )
    directory = expand_path(str(directory))
    directory.mkdir(parents=True, exist_ok=True)
    directory.chmod(0o700)
    cesar = raw.get("cesar", {})
    password = cesar.get("password")
    password_env = cesar.get("password_env")
    payload = config_to_dict(
        config, password=password, password_env=password_env
    )
    payload["watcher"]["headless"] = False
    payload["watcher"]["auto_sign"] = False
    payload["watcher"]["state_file"] = str(directory / "state.json")
    payload["updates"]["enabled"] = False
    payload["analytics"]["enabled"] = False
    payload["notifications"]["enabled"] = True
    target = directory / "config.toml"
    target.write_text(tomli_w.dumps(payload), encoding="utf-8")
    target.chmod(0o600)
    return Prepared(
        directory=directory,
        config=target,
        state=directory / "state.json",
        profile=config.watcher.profile_dir,
        cookies=config.watcher.http_cookies_file,
        signature=config.signature.file,
        diagnostics=paths.data_dir() / "diagnostics",
        log=paths.default_log_file(),
        inline_password=bool(password),
    )


def binary(explicit: str | None = None) -> Path:
    """Binaire `checkmate`, explicite, dans le PATH ou dans le workspace."""
    if explicit:
        path = expand_path(explicit)
        if path.is_file():
            return path
        raise RealTestError(f"binaire introuvable : {path}")
    override = os.environ.get("CHECKMATE_BIN")
    if override:
        path = expand_path(override)
        if path.is_file():
            return path
    found = shutil.which("checkmate")
    if found:
        return Path(found)
    repository = Path(__file__).resolve().parents[3]
    for profile in ("release", "debug"):
        candidate = repository / "rust" / "target" / profile / "checkmate"
        if candidate.is_file():
            return candidate
    raise RealTestError(
        "binaire checkmate introuvable : construire rust/ ou definir CHECKMATE_BIN"
    )


def summary(prepared: Prepared) -> str:
    size = (
        prepared.signature.stat().st_size
        if prepared.signature.is_file()
        else 0
    )
    return "\n".join(
        [
            f"configuration de test : {prepared.config}",
            f"etat isole            : {prepared.state}",
            f"profil navigateur     : {prepared.profile}",
            f"cookies HTTP          : {prepared.cookies}",
            f"signature             : {prepared.signature} ({size} octets)",
            f"diagnostics           : {prepared.diagnostics}",
            f"journal               : {prepared.log}",
            "mode                  : navigateur visible, confirmation obligatoire",
            "desactive             : mises a jour, statistiques",
        ]
    )


def command(prepared: Prepared, executable: Path) -> str:
    return f"{executable} run --once --config {prepared.config} --verbose"


def remove_secret_config(prepared: Prepared) -> None:
    """Supprime la configuration temporaire si elle contient un mot de passe."""
    if prepared.inline_password:
        prepared.config.unlink(missing_ok=True)


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Prepare un test de signature sur un compte CESAR reel."
    )
    parser.add_argument("--config", required=True, type=Path)
    parser.add_argument("--workdir", type=Path)
    parser.add_argument("--checkmate")
    parser.add_argument(
        "--no-self-test",
        action="store_true",
        help="ne pas lancer le pre-controle self-test",
    )
    parser.add_argument(
        "--yes",
        action="store_true",
        help="lance reellement la detection et la signature",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    args = _parser().parse_args(argv)
    try:
        prepared = prepare(args.config, args.workdir)
        executable = binary(args.checkmate)
    except RealTestError as exc:
        print(f"erreur : {exc}", file=sys.stderr)
        return 1
    print(summary(prepared))
    if not args.yes:
        print("\naucune signature envoyee. Commande prete :")
        print(f"  {command(prepared, executable)}")
        print("\nrelancer avec --yes pour executer le test.")
        return 0
    if not prepared.signature.is_file():
        print(
            f"erreur : signature absente : {prepared.signature}",
            file=sys.stderr,
        )
        return 1
    try:
        if not args.no_self_test:
            check = subprocess.run(
                [
                    str(executable),
                    "self-test",
                    "--config",
                    str(prepared.config),
                ],
                check=False,
            )
            if check.returncode != 0:
                print("pre-controle self-test en echec", file=sys.stderr)
                return check.returncode
        result = subprocess.run(
            [
                str(executable),
                "run",
                "--once",
                "--config",
                str(prepared.config),
                "--verbose",
            ],
            check=False,
        )
    finally:
        remove_secret_config(prepared)
    print("\napres le test :")
    print(f"  diagnostics : {prepared.diagnostics}")
    print(f"  journal     : {prepared.log}")
    print("  verifier l'etat dans CESAR puis la checklist #217.")
    if prepared.inline_password:
        print("  configuration temporaire supprimee (mot de passe en clair)")
    else:
        print(f"  configuration de test conservee : {prepared.config}")
    return result.returncode


if __name__ == "__main__":
    raise SystemExit(main())
