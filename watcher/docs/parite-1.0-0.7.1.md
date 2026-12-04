# Checklist de parité 1.0 Rust vs 0.7.1

Document de référence pour l'issue [#216](https://github.com/MattiaPARRINELLO/autologin/issues/216).

## Périmètre et méthode

- **Référence 0.7.1** : ligne Python `0.7.x`, comparée au tag stable `watcher-v0.7.0` et aux derniers betas `watcher-v0.7.1-beta.1..3` (aucun tag stable `0.7.1` publié au moment de la rédaction ; le delta `0.7.0..0.7.1-beta.3` ne change pas la surface CLI publique, il porte surtout des correctifs natifs/autostart/CESAR).
- **Cible 1.0** : binaires Rust `checkmate` et `checkmate-ui` sur la branche `beta` (HEAD `0b34aae` au moment de l'audit).
- **Preuves** : code source, docs utilisateur/architecture, tests Rust/Python, issues fermées. Les commandes citées ont été vérifiées dans l'arbre de travail, pas contre un vrai compte CESAR.
- **Légende** : `[x]` parité atteinte ; `[~]` écart justifié/non bloquant ; `[ ]` écart bloquant.

## Synthèse

| Domaine | Statut | Écarts bloquants | Notes |
|---|---|---|---|
| CLI | `[~]` | 0 | Surface renommée/restructurée ; fonctions couvertes par commandes natives ou UI. |
| Configuration | `[x]` | 0 | Schéma et valeurs par défaut compatibles, migration 0.7.x couverte. |
| Comportement moteur | `[x]` | 0 | Boucle, planning, dédup, reprise, dry-run/auto, blocage requis couverts. |
| Notifications | `[x]` | 0 | Natives Rust ; repli fenêtre de confirmation si service absent. |
| Autostart | `[x]` | 0 | systemd user Linux, Run HKCU Windows. |
| Mise à jour | `[x]` | 0 | Canaux, SHA256, REQUIRED/MIGRATION, rollback documenté. |
| Signature | `[~]` | 0 | CDP Rust remplace Playwright ; validation compte réel encore suivie hors parité fonctionnelle. |
| Capture/import signature | `[~]` | 0 | Capture CLI Playwright retirée ; dessin/import dans l'assistant GPUI. |
| Logs | `[x]` | 0 | `checkmate-watcher.log` + `checkmate-native.log`. |
| Support | `[x]` | 0 | Bundle ZIP natif, diagnostics signature conservés. |

**Conclusion : aucun écart bloquant identifié pour la parité fonctionnelle 1.0 vs 0.7.1.** Les écarts restants sont des changements de surface (nom binaire, CLI restructurée, capture Playwright remplacée par l'assistant natif) ou des validations terrain déjà suivies par d'autres issues.

## 1. CLI

### 1.1 Commandes et options

| Élément 0.7.1 (Python) | 1.0 Rust | Statut | Preuve | Écart / justification |
|---|---|---|---|---|
| `checkmate-watcher` (nom binaire) | `checkmate` | `[~]` | `watcher/pyproject.toml` (`project.scripts` historique) ; `rust/crates/checkmate-cli/src/args.rs` (`name = "checkmate"`), `packaging/build-linux.sh`, `packaging/build-windows.ps1` | Renommage assumé en 1.0. Les installeurs et docs 1.0 n'exposent que `checkmate`. |
| `run [--once --dry-run --auto --config]` | `checkmate run [--once --dry-run --auto --config --verbose]` | `[x]` | Python: `watcher/src/checkmate_watcher/cli.py` (`_add_run_args`, `COMMANDS`) ; Rust: `args.rs` `RunArgs`, `commands.rs` `run_command`, `watcher_engine::run` | Parité fonctionnelle. `--verbose` ajouté. |
| `status` | `checkmate status [--config --state]` | `[x]` | Python: `cli.py` `command_status` ; Rust: `args.rs` `StatusArgs`, `status()` affiche version, canal, planning, compteurs, dernière signature/erreur | Sortie texte différente mais informations clés présentes. |
| `self-test [--notify]` | `checkmate self-test [--config --notify --offline]` | `[x]` | Python: `cli.py` `command_self_test` ; Rust: `args.rs` `SelfTestArgs`, `self_test()` vérifie config, moteur signature, signature, session CESAR, notification optionnelle | `--offline` ajouté ; la vérification navigateur/trousseau/autostart détaillée 0.7.x est répartie entre self-test, UI et logs. |
| `setup [--no-browser]` | `checkmate setup [--config] [--no-browser caché]` | `[x]` | Python: `setup_server.py`/`cli.py` ; Rust: `args.rs` `SetupArgs`, `setup()` lance `checkmate-ui --setup` | Assistant natif GPUI. `--no-browser` accepté pour compatibilité mais sans effet navigateur. |
| `check-config` | `checkmate config show` + `checkmate self-test` | `[~]` | Python: `cli.py` `command_check_config` ; Rust: `commands.rs` `config show`, `args.rs` `self_test` | Pas de commande dédiée éponyme ; diagnostic équivalent couvert. Écart non bloquant. |
| `reset-state` | `checkmate state ...` (pas de reset dédié) | `[~]` | Python: `cli.py` COMMANDS inclut `reset-state` ; Rust: `commands.rs` `state show|mark|meta|window` | Le reset complet 0.7.x n'a pas d'équivalent CLI unique. Contournement documenté : arrêter le service puis supprimer `state.json` (`depannage.md`). Écart non bloquant. |
| `set-password` | `checkmate credentials set --username ...` avec `CHECKMATE_PASSWORD` | `[~]` | Python: `cli.py` `command_set_password` ; Rust: `commands.rs` `credentials_command` | Flux non interactif en 1.0 ; assistant GPUI et trousseau couvrent le cas utilisateur. Écart non bloquant. |
| `capture` | Assistant GPUI `checkmate-ui --setup` (dessin signature) | `[~]` | Python 0.7.0: `cli.py` `command_capture` (Playwright) ; Rust: pas de sous-commande `capture`, `setup` ouvre l'assistant natif ; `guide-utilisateur.md` onboarding étape Signature | Changement volontaire : suppression de Playwright en 1.0. Fonction couverte par l'UI native. |
| `import-signature --file` | Import JSON dans l'assistant GPUI | `[~]` | Python: `cli.py` `command_import_signature` ; Rust: pas de commande CLI dédiée ; `guide-utilisateur.md` "Importer le JSON" | Couvert par l'UI native. Pas de CLI dédiée ; écart non bloquant. |
| `test-notification` | Notification de test depuis tableau de bord / `checkmate self-test --notify` | `[~]` | Python: `cli.py` `command_test_notification` ; Rust: `self_test --notify`, UI tray/dashboard actions, `checkmate-ui` notify interne | Pas de commande CLI publique éponyme ; couverture fonctionnelle par UI et self-test. |
| `install-autostart` / `uninstall-autostart` | `checkmate-ui autostart enable|disable|status|restart` | `[x]` | Python: `cli.py` commandes autostart ; Rust: `checkmate-cli/src/integrations.rs` `autostart_command`, `checkmate-platform/src/autostart.rs` | Surface déplacée vers `checkmate-ui` (composant natif). Fonction équivalente. |
| `check-update` / `update` | `checkmate update check` / `checkmate update now --yes` | `[x]` | Python: `cli.py` `command_check_update`, `command_update` ; Rust: `commands.rs` `update_command`, `update_io.rs` | Parité fonctionnelle, sortie texte différente. |
| `support-bundle` | `checkmate support-bundle [--output]` | `[x]` | Python: `cli.py` `command_support_bundle` ; Rust: `commands.rs` `support_command`, `support_io.rs` | Parité. |
| `stats` | `checkmate status` + `checkmate analytics <event>` | `[~]` | Python: `cli.py` `command_stats` ; Rust: `status()` affiche compteurs, `analytics_command` enregistre événements | Pas de commande `stats` éponyme ; informations disponibles autrement. |
| `mark-signed` (absent 0.7.0 stable, présent besoin utilisateur) | `checkmate mark-signed` | `[x]` | Rust: `args.rs` `MarkSignedArgs`, `mark_signed()` ; `guide-utilisateur.md` section "Marquer le créneau comme signé" | Ajout 1.0 utile, pas une régression de parité. |
| `migrate` (0.7.x->1.0) | `checkmate migrate [--rollback --purge]` | `[x]` | Rust: `args.rs` `MigrateArgs`, `migration.rs`, `note-mise-a-jour.md` | Nouveau besoin 1.0, nécessaire à la migration. |
| `config/state/update/notes/analytics/broadcast/selectors/credentials` (services) | Sous-commandes `checkmate ...` | `[x]` | Rust: `commands.rs` usage, handlers dédiés | Surface plus explicite qu'en 0.7.x. |

### 1.2 Codes de sortie

| Comportement | 1.0 Rust | Statut | Preuve |
|---|---|---|---|
| Succès normal | `0` | `[x]` | `args.rs`/`commands.rs` retours 0 |
| Erreur d'usage/config | `1` ou `2` selon commande | `[~]` | `commands.rs` renvoie `2` pour usage, `1` pour erreurs ; Python 0.7.x était moins uniforme. Écart acceptable. |
| Mise à jour obligatoire bloquante (`run --once`) | `3` | `[x]` | `commands.rs` `BLOCKED_EXIT_CODE = 3`, `guide-utilisateur.md`, `depannage.md` |
| SIGINT | `130` | `[x]` | `migration-rust.md` "Codes de sortie" (#282), `watcher_engine` |

## 2. Écrans et interface

| Élément 0.7.1 | 1.0 Rust | Statut | Preuve | Écart / justification |
|---|---|---|---|---|
| Tableau de bord web local (pywebview/navigateur) | Tableau de bord natif GPUI (`checkmate-ui`) | `[x]` | `watcher/docs/architecture.md`, `rust/crates/checkmate-ui/`, `guide-utilisateur.md` | UI native, même fonctions principales. |
| Onboarding web (`setup_server.py`) | Assistant natif GPUI `checkmate-ui --setup` | `[x]` | `guide-utilisateur.md`, `args.rs` `setup()`, `note-mise-a-jour.md` | Portage natif terminé (note: ancienne limite #211 mentionnée dans docs historiques, assistant natif livré). |
| Icône zone de notification | Icône native `checkmate-ui --tray` | `[x]` | `tray_runner.rs`, `checkmate-platform/src/tray/`, `guide-utilisateur.md` | Parité fonctionnelle. |
| Menu icône: ouvrir, reconfigurer, tester notif, vérifier MAJ, quitter | Présent | `[x]` | `guide-utilisateur.md`, `tray_runner.rs` |
| Fenêtre "Nouveautés" après MAJ stable | Présente | `[x]` | `release_notes.rs`, `guide-utilisateur.md`, mémoire projet "popup nouveautés réservé aux releases stables" |
| Fenêtre modale de confirmation présence | Présente (native/notification) | `[x]` | `notify.rs ask`, `watcher_engine` |
| État bloqué mise à jour obligatoire | Bandeau rouge + icône attention | `[x]` | `guide-utilisateur.md`, `depannage.md`, `commands.rs BLOCKED_EXIT_CODE` |
| État migration intermédiaire | Bandeau orange | `[x]` | `guide-utilisateur.md`, `depannage.md` |

## 3. Configuration

| Élément | 1.0 Rust | Statut | Preuve |
|---|---|---|---|
| Format `config.toml` | Conservé | `[x]` | `checkmate-core/src/config.rs`, `config_io.rs`, compatibilité 0.7.x documentée |
| Sections CESAR/watcher/signature/notifications/schedule/updates/analytics/broadcast/selectors | Présentes | `[x]` | Python: `config.py` dataclasses ; Rust: `config.rs` structs `CesarConfig`, `WatcherConfig`, etc. |
| `poll_interval` défaut 10s en config générée, minimum 10s | Conservé | `[x]` | `config.rs` `default_config` met 10 ; `guide-utilisateur.md` indique 10 s ; mémoire projet note min 10 s |
| `transport = "http"` | Conservé | `[x]` | `config.rs` default `"http"`, `guide-utilisateur.md` |
| `http_cookies_file` | Conservé | `[x]` | `config.rs`, `paths.rs`, `guide-utilisateur.md` |
| `auto_sign`, `visible_on_sign`, `confirm_timeout`, `prompt_retry` | Conservés | `[x]` | `config.rs` `WatcherConfig` |
| `updates.channel` + alias `include_prerelease` | Conservés | `[x]` | Python: `parse_updates_channel` ; Rust: `config.rs` `parse_updates_channel`, tests de compatibilité |
| Réécriture TOML sans perte de commentaires | `[~]` | `[~]` | `migration-rust.md` risque connu : réécriture peut perdre commentaires, comme `tomli_w`. Écart non bloquant, connu. |
| Migration 0.7.x avec sauvegarde `.bak-*` | Présent | `[x]` | `migration.rs`, `checkmate migrate`, `note-mise-a-jour.md` |

## 4. Comportement moteur

| Élément | 1.0 Rust | Statut | Preuve |
|---|---|---|---|
| Surveillance uniquement dans les plages horaires | `[x]` | `[x]` | `checkmate-core/src/schedule.rs`, `engine.rs`, `watcher_engine.rs` ; tests Python/Rust de planning |
| Détection HTTP du calendrier CESAR | `[x]` | `[x]` | `cesar_http.rs`, `checkmate-core/src/detection.rs`, `architecture.md` |
| Dédoublonnage TTL | `[x]` | `[x]` | `state.rs`/`state_io.rs`, `config watcher.dedupe_ttl` |
| Reprise après redémarrage / créneau déjà signé | `[x]` | `[x]` | `state` window signed, `guide-utilisateur.md` |
| Confirmation utilisateur avant signature | `[x]` | `[x]` | `watcher_engine`/`notify::ask`, `guide-utilisateur.md` |
| "Absent" marque le créneau terminé | `[x]` | `[x]` | `guide-utilisateur.md`, `state` window reason |
| Sans réponse : pas de signature, relance après `prompt_retry` | `[x]` | `[x]` | `guide-utilisateur.md`, `config` `prompt_retry` |
| `--dry-run` détecte sans signer | `[x]` | `[x]` | `args.rs` RunArgs, `commands.rs` run_command, `guide-utilisateur.md` |
| `--auto` signe sans confirmation | `[x]` | `[x]` | idem |
| Instance unique | `[x]` | `[x]` | `instance.rs`, `guide-utilisateur.md` "Un seul CheckMate tourne à la fois" |
| API locale 127.0.0.1 tokenisée pour l'UI | `[x]` | `[x]` | `runtime.rs`, `status_server` historique/`runtime` Rust, `architecture.md` |
| Selecteurs distants HTTPS avec cache/fallback | `[x]` | `[x]` | `selectors_io.rs`, `remote_selectors.rs`, `commands.rs selectors`, `guide-utilisateur.md`, `CHECKMATE_REMOTE_SELECTORS=0` |
| Retrait API locale/runtime.json prévu en T6/T7 | `[~]` | `[~]` | `architecture.md` "retrait prévu..." ; pas bloquant pour la parité 0.7.1. |

## 5. Notifications

| Élément | 1.0 Rust | Statut | Preuve |
|---|---|---|---|
| Notification d'émargement détecté | `[x]` | `[x]` | `notify.rs`, `watcher_engine.rs` |
| Notification de mise à jour | `[x]` | `[x]` | `update_io.rs`/`watcher_engine.rs`, `guide-utilisateur.md` |
| Notification identique remplace la précédente | `[x]` | `[x]` | `notify.rs` `replace_id`, `guide-utilisateur.md` |
| Repli fenêtre de confirmation si service absent | `[x]` | `[x]` | `notify.rs` `ask`/fallback, `depannage.md` |
| Nom d'application "CheckMate" | `[x]` | `[x]` | `config.rs` `NotificationConfig.app_name` |

## 6. Autostart

| Élément | 1.0 Rust | Statut | Preuve |
|---|---|---|---|
| Linux systemd utilisateur `checkmate-watcher.service` | `[x]` | `[x]` | `autostart.rs`, `packaging/install.sh`, `guide-utilisateur.md` |
| Windows HKCU Run `CheckMate` | `[x]` | `[x]` | `autostart.rs`, `packaging/checkmate.iss`, `depannage.md` |
| Enable/disable/status/restart | `[x]` | `[x]` | `integrations.rs` `autostart_command` |
| Désinstallation retire l'entrée | `[x]` | `[x]` | `checkmate.iss`, `guide-utilisateur.md` |

## 7. Mise à jour

| Élément | 1.0 Rust | Statut | Preuve |
|---|---|---|---|
| Vérification au démarrage | `[x]` | `[x]` | `watcher_engine.rs`, `updates` policy, `guide-utilisateur.md` |
| Canaux `stable`/`beta` | `[x]` | `[x]` | `config.rs`, `checkmate-core/src/policy.rs`/`updates`, `commands.rs config channel` |
| Pas de rétrogradation automatique | `[x]` | `[x]` | `migration-rust.md` règle, `guide-utilisateur.md` |
| SHA256 vérifié avant installation | `[x]` | `[x]` | `update_io.rs`, `depannage.md` |
| `CHECKMATE-REQUIRED` bloque la surveillance | `[x]` | `[x]` | `commands.rs` BLOCKED_EXIT_CODE, `watcher_engine.rs`, `guide-utilisateur.md`, `depannage.md` |
| `CHECKMATE-MIGRATION` impose étape intermédiaire | `[x]` | `[x]` | `update_policy`, `guide-utilisateur.md`, `depannage.md` |
| Notes de nouveauté stables majeures/mineures | `[x]` | `[x]` | `release_notes.rs`/`release_notes_io.rs`, `release_notes.json`, `guide-utilisateur.md` |
| Retour arrière par réinstallation version précédente | `[x]` | `[x]` | `guide-utilisateur.md`, `note-mise-a-jour.md` |

## 8. Signature

| Élément | 1.0 Rust | Statut | Preuve |
|---|---|---|---|
| Signature rejouée automatiquement sur confirmation | `[x]` | `[x]` | `checkmate-browser/src/sign.rs`, `trace.rs`, `confirm.rs`, `watcher_engine` |
| Session CESAR réutilisée (cookie PHPSESSID) | `[x]` | `[x]` | `session.rs`, `architecture.md` |
| Chrome for Testing épinglé, SHA-256 | `[x]` | `[x]` | `download.rs`, `compatibilite-navigateurs.md` |
| Tracé refusé si réduit à un point/ligne | `[x]` | `[x]` | `trace.rs`, `depannage.md` |
| Diagnostics 5 dernières tentatives | `[x]` | `[x]` | `diagnostics.rs`, `support_io.rs`, `depannage.md` |
| Reprise navigateur fermé avant confirmation | `[x]` | `[x]` | `architecture.md` |
| Validation compte réel CESAR | `[~]` | `[~]` | `migration-rust.md` indique "vrai CESAR non sollicité, validation ouverte en T7" ; émulateur vert. Écart terrain, pas un manque de fonctionnalité implémentée. |

## 9. Capture / signature enregistrée

| Élément 0.7.1 | 1.0 Rust | Statut | Preuve |
|---|---|---|---|
| `capture` CLI ouvre fenêtre Playwright | Remplacé par assistant GPUI | `[~]` | Python 0.7.0 `command_capture` ; Rust `setup` natif, pas de commande capture ; `guide-utilisateur.md` | Changement justifié par sortie de Python/Playwright. |
| Import signature JSON CLI | Import dans assistant GPUI | `[~]` | Python `import-signature` ; `guide-utilisateur.md` onboarding | Couvert par UI. |
| Fichier `signature.json` compatible | Conservé | `[x]` | `checkmate-core/src/signature.rs`, `migration-rust.md` |

## 10. Logs

| Élément | 1.0 Rust | Statut | Preuve |
|---|---|---|---|
| Journal moteur `checkmate-watcher.log` | `[x]` | `[x]` | `logging.rs`, `paths.rs`, `depannage.md` |
| Journal natif `checkmate-native.log` | `[x]` | `[x]` | `depannage.md`, `migration-rust.md` |
| Pas de secret/mot de passe dans logs | `[x]` | `[x]` | `architecture.md` frontière sécurité, `support_io` redaction |
| `--verbose` | `[x]` | `[x]` | `args.rs` RunArgs.verbose, `commands.rs` run_command |

## 11. Support / diagnostic

| Élément | 1.0 Rust | Statut | Preuve |
|---|---|---|---|
| `support-bundle` ZIP sans secrets | `[x]` | `[x]` | `support_io.rs`, `commands.rs`, `depannage.md` |
| Diagnostics signature inclus | `[x]` | `[x]` | `support_io.rs` inclut `diagnostics/`, `depannage.md` |
| `self-test` | `[x]` | `[x]` | `args.rs`, `watcher_engine::signature_engine_status` |

## 12. Écarts restants et suivi

| Écart | Gravité | Justification | Suivi |
|---|---|---|---|
| Pas de commande CLI éponyme `capture`, `check-config`, `reset-state`, `set-password`, `test-notification`, `import-signature`, `stats` | Non bloquant | Fonctions couvertes par `setup` GPUI, `config/state/credentials/analytics/support-bundle`, tableau de bord, ou procédure documentée. | Aucun. Documenter si des utilisateurs scripts dépendent des anciens noms. |
| Nom binaire `checkmate-watcher` -> `checkmate` | Non bloquant | Renommage 1.0 assumé, installeurs/docs alignés. | Aucun. |
| Validation signature sur vrai compte CESAR non rejouée | Non bloquant pour parité fonctionnelle, bloquant pour clôture T7 validation terrain | Émulateur et CI verts, risque terrain restant. | [#217](https://github.com/MattiaPARRINELLO/autologin/issues/217) (référencé par migration-rust.md). |
| Perte possible de commentaires lors réécriture `config.toml` | Non bloquant | Comportement connu, identique à l'ancien `tomli_w`. | Risque consigné dans `migration-rust.md`. |
| Retrait `runtime.json`/API locale différé | Non bloquant | Compatibilité UI pendant transition. | Suivi par l'architecture T6/T7. |

Aucun écart bloquant de parité fonctionnelle n'a été identifié. Aucun nouvelle issue n'est ouverte par cet audit ; les points terrain restants sont déjà suivis.
