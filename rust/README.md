# Workspace Rust de CheckMate

Remplissage progressif du watcher, tranche par tranche. Le Python reste la
reference fonctionnelle jusqu'a la release `1.0.0`.

## Structure

| Crate | Role | Dependances autorisees |
|---|---|---|
| `checkmate-core` | Regles metier pures, sans entree/sortie, sans horloge, sans reseau | aucune crate du workspace |
| `checkmate-browser` | Telechargement, lancement et pilotage CDP de Chrome for Testing | `checkmate-core` et crates externes epinglees |
| `checkmate-platform` | Fenetre native, icone, notifications, autostart, trousseau, chemins | `checkmate-core`, `checkmate-browser` et crates externes epinglees |
| `checkmate-ui` | Vues GPUI, composants, navigation | `checkmate-core`, `checkmate-platform` |
| `checkmate-cli` | Binaire `checkmate` et commandes | `checkmate-core`, `checkmate-platform`, `checkmate-ui` |

Les frontieres sont verifiees mecaniquement :

```bash
python3 scripts/check-boundaries.py
```

## Interface GPUI

La crate `checkmate-ui` utilise `gpui =0.2.2`, epingle sans branche. La
procedure de montee, les features par plateforme et les limites connues sont
dans [`watcher/docs/architecture.md`](../watcher/docs/architecture.md#interface-native-gpui).

Le binaire `checkmate-ui` lit `runtime.json` ecrit par Python et n'ecrit aucun
fichier de donnees. `CHECKMATE_HEADLESS=1` interdit toute fenetre.

### Integrations systeme

`checkmate-ui --tray` porte l'icone native, `checkmate-ui notify` envoie une
notification et `checkmate-ui autostart` gere le demarrage automatique. Les
details de plateforme sont dans
[`watcher/docs/architecture.md`](../watcher/docs/architecture.md#integrations-systeme-t2).

## Services applicatifs (T3)

Le binaire `checkmate` porte les services annexes : `config`, `state`, `update`,
`run`, `status`, `self-test`, `migrate`, `capture`, `setup`, `release-channel`,
`notes`, `grades`, `analytics`, `broadcast`, `selectors`, `support-bundle` et
`credentials`. `checkmate help` liste les sous-commandes, analysées par clap.
`grades check` force une verification des notes, `grades list` affiche la page
sans modifier l'etat et `grades history` relit les notes deja detectees.

`checkmate run` exécute la boucle de surveillance : planning, détection HTTP,
déduplication, confirmation, signature par CDP Rust, migration des fichiers et
API locale. Le code applicatif est entièrement Rust depuis la 1.0.

- `checkmate-core` contient les regles pures : configuration, planning, etat,
  versions, politique, notes, analytics, diffusion, selecteurs et support.
- `checkmate-platform` contient les entrees/sorties : verrou et ecriture
  atomique, journal tournant, trousseau et repli chiffre, client GitHub avec
  cache court, telechargement verifie, installation detachee, archive ZIP.

## Fixtures de parite

`fixtures/parity/` contient les cas de reference : `config`, `schedule`,
`release_notes`, `updates`. Chaque fichier liste des cas nommes avec une entree
et une attente, y compris les cas d'erreur.

`crates/checkmate-core/tests/parity_fixtures.rs` rejoue chaque cas avec les
implementations Rust et compare les valeurs attendues.

Quand un comportement change, la fixture et l'implementation Rust evoluent
ensemble.

## Benchmark

`scripts/benchmark.py` mesure le demarrage du binaire, son pic de memoire, son
temps CPU et sa taille, puis compare aux budgets de
`benchmarks/budgets.json`.

```bash
cargo build --release -p checkmate-cli
python3 scripts/benchmark.py --no-build
```

Le rapport JSON est ecrit dans `benchmarks/report.json`, ignore par git. Le
script sort en code 1 des qu'un budget obligatoire est depasse.

Les metriques qui dependent de l'interface GPUI ou du moteur de detection
(`ui_startup_ms`, `rss_ui_mib`, `cpu_idle_percent`, `detection_p95_ms`) sont
declarees `required: false` et signalees comme en attente. Elles deviennent
obligatoires aux tranches T1 et T4.

La memoire est lue dans `/proc/<pid>/status` (`VmHWM`) sous Linux et via
`GetProcessMemoryInfo` sous Windows, pendant une execution retenue par
`--bench-hold-ms`.

## Version

La version du workspace suit `VERSION`, propagee par
`python3 scripts/set_version.py` dans `rust/Cargo.toml` et `rust/Cargo.lock`.

Le toolchain est epingle dans `rust-toolchain.toml`.

## Commandes

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
python3 scripts/check-boundaries.py
```

## Suivi

L'epic principal est [#144](https://github.com/MattiaPARRINELLO/autologin/issues/144).
La repartition des responsabilites entre Python et Rust est decrite dans
[`watcher/docs/migration-rust.md`](../watcher/docs/migration-rust.md).
