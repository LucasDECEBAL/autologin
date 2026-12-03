# Note de mise à jour : passer à CheckMate 1.0

Texte destiné aux personnes qui ont déjà installé CheckMate, à publier avec la
version 1.0. Remplacer `<version>` par le numéro réel avant publication.

---

## Tu utilises déjà CheckMate ? Lis ceci avant de mettre à jour

La version 1.0 remplace l'application Python par deux binaires Rust,
`checkmate` et `checkmate-ui`. Ta configuration, ta signature, ton état et ton
mot de passe sont conservés. Les installeurs ne livrent plus Python.

### Windows

1. Télécharge `CheckMate-Setup-<version>.exe` depuis la page des releases.
2. Lance l'installeur. Il supprime l'ancien bundle Python (`_internal`) avant
   d'installer les nouveaux binaires.
3. La configuration et la signature restent dans
   `%LOCALAPPDATA%\checkmate-watcher`.

Le raccourci du menu Démarrer ouvre désormais le tableau de bord GPUI. Si
l'application ne se relance pas à la fin de l'installation, ouvre-la depuis le
menu Démarrer.

### Linux

1. Télécharge `CheckMate-linux-<version>.tar.gz` depuis la page des releases.
2. Décompresse l'archive et lance `./install.sh`.

L'installateur copie `checkmate` et `checkmate-ui` dans `~/.local/bin`, réutilise
`~/.config/checkmate-watcher/config.toml` et redémarre le service s'il tournait
déjà. L'ancien dossier `~/.local/share/checkmate-watcher` peut garder des
fichiers Python inutilisés à côté des données : ils ne sont plus lus par le
moteur Rust.

### Migration des fichiers

Au premier lancement, `checkmate` sauvegarde `config.toml` et `state.json` avant
la première écriture Rust, puis marque l'état migré. Les sauvegardes portent le
suffixe `.bak-<horodatage>`.

Pour la lancer ou la vérifier à la main :

```bash
checkmate migrate
```

Pour restaurer la sauvegarde la plus récente :

```bash
checkmate migrate --rollback
```

Le format de `state.json` reste compatible : les clés inconnues sont conservées.

## Vérifier la version installée

Le numéro de version est affiché en haut du tableau de bord. En ligne de
commande :

```bash
checkmate --version
checkmate-ui --version
```

## En cas de souci

Vérifie l'installation :

```bash
checkmate self-test --notify
```

Les journaux Linux :

```bash
journalctl --user -u checkmate-watcher -f
```

Sous Windows, ouvre le tableau de bord et consulte la section Journal, ou lis
`%LOCALAPPDATA%\checkmate-watcher\Logs\checkmate-watcher.log`.

Pour revenir à une version précédente, réinstalle son archive ou son installeur
depuis la page des releases : la configuration déjà présente est relue. Une
mise à jour n'efface ni `config.toml`, ni la signature, ni l'état.
