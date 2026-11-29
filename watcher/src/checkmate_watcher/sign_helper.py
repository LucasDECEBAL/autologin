"""Helper de signature appele par la boucle Rust.

La detection, le planning et l'etat appartiennent au binaire `checkmate`. Seule
la signature navigateur reste ici jusqu'a la tranche T5. Le helper lit la
configuration et la signature habituelles, ouvre CESAR, signe et rend une ligne
JSON sur la sortie standard. Il n'ecrit ni configuration ni etat.
"""

from __future__ import annotations

import argparse
import asyncio
import dataclasses
import json
import os
import sys
from pathlib import Path

from .cesar import CesarError, CesarSession
from .config import ConfigError, load_config
from .signature import load_signature

DEFAULT_TIMEOUT = 600.0


def _result(status: str, **values) -> dict:
    return {"status": status, **values}


def apply_env(config):
    """Remplace le mot de passe par celui fourni par la boucle Rust.

    Rust lit le trousseau et son repli chiffre, puis transmet les identifiants
    par l'environnement. Cela evite que Python cherche un secret que seul Rust
    sait lire.
    """
    password = os.environ.get("CHECKMATE_PASSWORD")
    if not password:
        return config
    username = os.environ.get("CHECKMATE_USERNAME") or config.cesar.username
    cesar = dataclasses.replace(
        config.cesar, username=username, password=password
    )
    return dataclasses.replace(config, cesar=cesar)


async def _sign(config, dry_run: bool) -> dict:
    session = CesarSession(config)
    await session.open(headless=config.watcher.headless)
    try:
        signal = await session.check()
        if signal is None:
            return _result("no_signal")
        if dry_run:
            return _result("dry_run", label=signal.label)
        points = load_signature(config.signature.file)
        confirmation = await session.sign(points)
        return _result("signed", confirmation=confirmation)
    finally:
        await session.close()


def _parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        prog="checkmate-sign-helper",
        description="Signe un emargement CESAR pour la boucle Rust.",
    )
    parser.add_argument("--config", required=True)
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT)
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = _parse_args(argv)
    try:
        config = apply_env(load_config(Path(args.config).expanduser()))
    except ConfigError as error:
        print(
            json.dumps(
                _result("failed", kind="config", message=str(error)),
                ensure_ascii=False,
            )
        )
        return 1
    try:
        result = asyncio.run(
            asyncio.wait_for(_sign(config, args.dry_run), timeout=args.timeout)
        )
    except CesarError as error:
        result = _result("failed", kind="cesar", message=str(error))
    except TimeoutError:
        result = _result(
            "failed", kind="timeout", message="signature interrompue"
        )
    except Exception as error:
        result = _result(
            "failed", kind=type(error).__name__, message=str(error)
        )
    print(json.dumps(result, ensure_ascii=False))
    return 0 if result["status"] != "failed" else 1


if __name__ == "__main__":
    sys.exit(main())
