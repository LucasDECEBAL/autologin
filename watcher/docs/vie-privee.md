# Vie privée

## Compteurs d'usage anonymes

CheckMate n'a pas de compte, pas de publicité et ne suit pas ce que tu fais sur
CESAR. Il envoie seulement deux petits événements à un compteur auto-hébergé :

- `install`, une fois par ordinateur ;
- `signature`, une fois par émargement réussi.

Chaque événement contient uniquement :

- un identifiant d'installation aléatoire (32 caractères hexadécimaux), créé au
  premier lancement et stocké dans `install-id` ;
- la version de CheckMate ;
- la famille du système (`windows`, `linux`, `macos`, `other`) ;
- le nom de l'événement.

Le compteur ne stocke ni adresse IP, ni identifiant CESAR, ni mot de passe, ni
le tracé de la signature, ni le planning. Ces données servent seulement à
compter les installations et les signatures.

Tu peux désactiver ces envois à tout moment dans `config.toml` :

```toml
[analytics]
enabled = false
```

ou avec la variable d'environnement `CHECKMATE_ANALYTICS=0`. L'identifiant
d'installation reste sur ton ordinateur ; supprimer le dossier de données le
supprime aussi.

Les messages diffuses sont un canal public en lecture seule : l'application
recupere la liste pour afficher les annonces de l'equipe, sans rien envoyer.
Seul le dernier identifiant vu reste dans `state.json`. Pour couper ce canal :

```toml
[broadcast]
enabled = false
```

## Services contactés

- l'instance CESAR Emineo configurée dans l'assistant ;
- l'API GitHub des releases, si les mises à jour sont activées ;
- le compteur de statistiques (`main.mprnl.fr/cm-stats`), si les statistiques
  sont activées ;
- le canal de messages (`main.mprnl.fr/cm-stats/api/messages`), si les messages
  sont activés.

## Ce qui est stocké

| Donnée | Emplacement | Remarque |
|--------|-------------|----------|
| Identifiant CESAR | configuration | en clair, fichier lisible par toi seul |
| Mot de passe | trousseau du système, fichier env ou repli chiffré | voir ci-dessous |
| Signature | `signature.json` | points du tracé, pas une image |
| Session CESAR | profil Chrome for Testing et `http-cookies.json` | cookies du navigateur et de la detection HTTP, permissions `600` pour le fichier HTTP |
| Planning et état | configuration et `state.json` | créneaux et émargements traités |
| Notes CESAR et historique | `state.json` | libellés et valeurs des notes détectées, permissions `600` sous Linux |
| Logs | dossier de logs | horodatés, sans mot de passe ni note |

Les notes restent sur l'ordinateur. La notification peut afficher le cours et la
note sur l'écran verrouillé ou dans le centre de notifications : désactive les
notifications ou l'aperçu de l'écran verrouillé si ton écran peut être vu par
quelqu'un d'autre.

Les chemins exacts s'affichent avec :

```bash
checkmate config path
```

## Mot de passe

- **Windows et macOS** : Credential Manager ou Keychain, via le trousseau du
  système.
- **Linux** : fichier `~/.config/checkmate-watcher/env`, permissions `600`,
  utilisé par le service systemd.
- Si le trousseau est indisponible, CheckMate utilise un fichier local chiffré
  dans le dossier de données, limité aux permissions `600`. Ce repli protège
  contre une lecture accidentelle, pas contre un attaquant qui exécute déjà du
  code sous ton compte.

Le mot de passe n'apparaît jamais dans les logs, les notifications ou les
messages d'erreur.

## Page d'onboarding

L'assistant s'ouvre dans une fenêtre GPUI. Le service de configuration Python
qu'il utilise encore est servi uniquement sur `127.0.0.1`, avec un jeton
aléatoire dans l'URL. Il ne charge aucune ressource externe et ne peut pas être
ouvert depuis une autre machine. Son portage natif est suivi dans
[#211](https://github.com/MattiaPARRINELLO/autologin/issues/211).

## Suppression

Désinstaller l'application ne supprime pas la configuration ni la signature.
Pour tout effacer :

**Windows** : supprime `%LOCALAPPDATA%\checkmate-watcher`.
**Linux** :

```bash
rm -rf ~/.config/checkmate-watcher ~/.local/share/checkmate-watcher
rm -rf ~/.local/state/checkmate-watcher
```

Le profil Chrome for Testing se trouve dans le dossier de données
(`~/.local/share/checkmate-watcher/profile` sous Linux,
`%LOCALAPPDATA%\checkmate-watcher\profile` sous Windows).
