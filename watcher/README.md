# CheckMate : ressources produit

Depuis la 1.0, l'application est entièrement écrite en Rust et vit dans
[`../rust/`](../rust/). Ce dossier garde les ressources qui ne sont pas du code
applicatif :

- `docs/` : guide utilisateur, architecture, dépannage et notes de migration.
- `packaging/` : archive Linux et installeur Windows Inno Setup, construits
  autour des binaires Rust `checkmate` et `checkmate-ui`.
- `assets/` : icônes de l'application.
- `selectors.json` : sélecteurs CSS servis à distance, pour réparer CESAR sans
  réinstallation.
- `systemd/` : unités utilisateur pour une installation manuelle.
- `presentation/` : page de présentation HTML.
- `config.example.toml` : exemple de configuration.

## Documentation

- [Guide utilisateur](docs/guide-utilisateur.md)
- [Architecture](docs/architecture.md)
- [Dépannage](docs/depannage.md)
- [Mentions légales](docs/mentions-legales.md)
- [Test sur compte réel](docs/test-compte-reel.md)
- [Migration Rust](docs/migration-rust.md)
- [Présentation HTML](presentation/index.html)

## Développement

Les commandes de build, de test et de lint sont celles du workspace Rust :

```bash
cd ../rust
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

L'émulateur CESAR de test reste en Python dans [`../emulator/`](../emulator/).
