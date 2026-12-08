# Tailles et démarrage comparés

Ce document publie les mesures de la version 1.0 Rust face à la version 0.7
Python. Les chiffres servent de référence pour la sortie de Python de
l'installeur ([#211](https://github.com/MattiaPARRINELLO/autologin/issues/211)).
Ils sont reproductibles avec les commandes indiquées.

## Environnement de mesure

- Date : 2 décembre 2026.
- Machine : Garuda Linux, noyau 6.18.65, x86_64, 8 cœurs, 30 Gio de RAM.
- Rust 1.100.0, build `--release`.
- Python 3.12.14 dans le venv `watcher/.venv` (`uv sync`).
- Les tailles Windows viennent des artefacts publiés sur GitHub, pas d'une
  compilation locale.

## Tailles

| Artefact | 0.7.0 Python | 1.0.0 Rust | Écart |
|---|---|---|---|
| Installeur Windows | 47,51 Mio | 6,51 Mio | -86,3 % |
| Archive Linux | 0,33 Mio | 13,68 Mio | non comparable |

Lecture :

- L'installeur Windows 0.7.0 embarque Python, PyInstaller et Playwright.
  L'installeur 1.0.0 ne contient que `checkmate.exe`,
  `checkmate-watcher.exe`, `checkmate-ui.exe`, l'icône, la licence, le README
  et `config.example.toml`.
- L'archive Linux 0.7.0 n'est pas un paquet autonome : elle contient les sources
  Python et un `install.sh` qui demande Python et `uv` pour installer les
  dépendances. L'archive 1.0.0 est autonome : elle contient les deux binaires
  Rust (11,96 Mio pour `checkmate`, 20,50 Mio pour `checkmate-ui`) et ne demande
  ni Python ni `uv`.

Reproduire :

```bash
cd rust
cargo build --release -p checkmate-cli --bin checkmate --bin checkmate-ui
cd ../watcher
bash packaging/build-linux.sh
```

Le script affiche la taille de chaque binaire et de l'archive, et refuse
l'archive si un fichier `.py` y apparaît. Côté Windows,
`packaging/build-windows.ps1` refuse aussi un `.py` dans le dossier préparé, et
`packaging/verify-installer.ps1` vérifie qu'aucun fichier Python n'est installé.

Les tailles des releases publiées se lisent avec :

```bash
gh release view watcher-v1.0.0-beta.17 --json assets \
  --jq '.assets[] | "\(.name) \(.size)"'
gh release view watcher-v0.7.0 --json assets \
  --jq '.assets[] | "\(.name) \(.size)"'
```

## Démarrage

Mesure du démarrage de la CLI, 20 exécutions après échauffement, valeur p95 :

| Métrique | Python 0.7 | Rust 1.0 |
|---|---|---|
| Démarrage mural (p95) | 962,6 ms | 3,0 ms |
| CPU au démarrage (p95) | 315,5 ms | non mesuré par le harnais |
| Pic mémoire (RSS) | 43,5 Mio | 4,56 Mio |

La commande comparée est `checkmate-watcher --version` côté Python et
`checkmate --version` côté Rust : elle charge la ligne de commande complète et
affiche la version, sans ouvrir de fenêtre.

Reproduire côté Rust :

```bash
cd rust
python3 scripts/benchmark.py --runs 20
```

Reproduire côté Python, depuis la racine du dépôt :

```bash
cd watcher && uv sync
python3 - <<'PY'
import os, statistics, subprocess, time
cmd = [".venv/bin/checkmate-watcher", "--version"]
for _ in range(3):
    subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
walls, cpus, peaks = [], [], []
for _ in range(20):
    start = time.perf_counter()
    process = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(0.25)
    try:
        for line in open(f"/proc/{process.pid}/status"):
            if line.startswith("VmHWM:"):
                peaks.append(int(line.split()[1]) / 1024)
                break
    except OSError:
        pass
    _, _, usage = os.wait4(process.pid, 0)
    cpus.append((usage.ru_utime + usage.ru_stime) * 1000)
    walls.append((time.perf_counter() - start) * 1000)
def p95(values):
    values = sorted(values)
    return values[round(0.95 * (len(values) - 1))]
print(f"mural p95 : {p95(walls):.1f} ms")
print(f"cpu p95 : {p95(cpus):.1f} ms")
print(f"rss max : {max(peaks):.1f} Mio")
PY
```

## Limites

- Ces valeurs viennent d'une seule machine Linux. Windows et macOS doivent être
  mesurés sur leurs runners avant une release stable.
- Le démarrage de la fenêtre GPUI n'est pas mesuré ici : le harnais existant
  couvre la CLI. `ui_startup_ms` reste déclaré sans mesure dans
  `rust/benchmarks/budgets.json`.
- Le comparatif Windows ne porte que sur la taille de l'installeur publié, pas
  sur son temps de démarrage.
