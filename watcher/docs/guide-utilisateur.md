# Guide utilisateur

## Ce que fait CheckMate

CheckMate surveille CESAR Emineo pendant tes créneaux de cours. Dès qu'un
formateur ouvre l'émargement, tu reçois une notification, tu confirmes ta
présence, et la signature est rejouée automatiquement.

Pendant l'attente, aucun navigateur visible. Une fenêtre s'ouvre uniquement au
moment de signer, puis se referme.

> **Avertissement.** CheckMate signe uniquement **ta** présence, pour un cours
> auquel tu assistes réellement. Ne l'utilise pas pour falsifier une présence :
> signer pour un cours auquel tu n'assistes pas, ou à la place de quelqu'un
> d'autre, est un usage détourné. L'auteur n'est pas responsable de ce qui est
> fait avec le logiciel. Le projet n'est ni affilié à CESAR, ni à Emineo
> Education, ni à ton établissement ; CESAR et Emineo sont des marques
> d'Emineo Education et de leurs titulaires respectifs. Détails dans les
> [mentions légales](mentions-legales.md).

## Prérequis

- Windows 10 ou 11, ou une distribution Linux avec systemd.
- Une connexion Internet au premier lancement : CheckMate télécharge Chrome for
  Testing s'il ne le trouve pas.
- L'ordinateur allumé et la session ouverte au moment du cours.

## Installation sur Windows

1. Télécharge `CheckMate-Setup-<version>.exe` depuis les releases GitHub.
2. Lance l'installeur. Il s'installe dans ton dossier utilisateur, sans droits
   administrateur.
3. Windows SmartScreen peut afficher un avertissement tant que l'exécutable
   n'est pas signé. Clique sur "Informations complémentaires" puis
   "Exécuter quand même".
4. À la fin, l'onboarding s'ouvre dans une fenêtre CheckMate native.

L'installeur crée un raccourci "CheckMate" dans le menu Démarrer. Le raccourci
ouvre le tableau de bord. L'installeur active aussi le démarrage automatique à
l'ouverture de session : une entrée `CheckMate` dans la clé `Run` de
l'utilisateur. La désinstallation retire cette entrée, sans toucher au reste de
la configuration.

## Installation sur Linux

Télécharge l'archive `CheckMate-linux-<version>.tar.gz`, extrais-la, puis :

```bash
./install.sh
```

L'archive ne contient aucun interpréteur Python : elle fournit les binaires
`checkmate` et `checkmate-ui`. L'assistant de configuration est natif et
utilise `checkmate-ui --setup`.

L'installateur copie les deux binaires dans `~/.local/bin`, crée une
configuration initiale dans `~/.config/checkmate-watcher/config.toml` si elle
manque, et active l'unité systemd utilisateur
(`checkmate-watcher.service`). Il redémarre aussi le service s'il tournait déjà,
pour que le nouveau binaire soit réellement utilisé. La désactiver retire
l'unité proprement :

```bash
checkmate-ui autostart disable
```

## Onboarding

L'assistant GPUI est natif (`checkmate-ui --setup`). Il ne dépend plus de Python
ni d'un serveur local de configuration.


1. **Mise en route** : ce que fait CheckMate et ce qui reste sur l'ordinateur.
2. **Connexion CESAR** : identifiant et mot de passe, avec un test de connexion
   réel avant l'enregistrement. Le mot de passe peut être collé avec
   Ctrl+V et affiché ou masqué avec le bouton « Afficher / Masquer ».
3. **Signature** : dessin à la souris ou au doigt. Tu peux aussi importer une
   image de signature (PNG ou JPG) via le bouton "Parcourir...".
4. **Planning** : jours et créneaux surveillés. Par défaut, du lundi au vendredi,
   09:00-12:00 et 13:30-16:30.
5. **Finition** : récapitulatif du compte et démarrage automatique.

![Onboarding, première étape](assets/onboarding.png)

## Pendant un cours

- CheckMate vérifie CESAR toutes les 10 secondes, uniquement dans les créneaux.
  La detection se fait en HTTP leger, sans garder Chromium ouvert.
- Dès que l'émargement apparaît, une fenêtre CheckMate s'ouvre avec le nom du
  créneau et le temps restant. Aucun navigateur ne s'ouvre à ce stade.
- Trois choix sont proposés : "Je suis présent", "Je suis absent" et
  "J'ai signé à la main sur CESAR". Ce dernier sert uniquement si tu as déjà
  signé toi-même sur le site : CheckMate marque alors le créneau comme signé
  sans envoyer de signature.
- Sur "Je suis absent", CheckMate arrête la surveillance jusqu'au créneau
  suivant. Ce choix est mémorisé, même après un redémarrage.
- Sur "Je suis présent", un navigateur visible s'ouvre avec la même session CESAR.
  Un overlay CheckMate animé accompagne le tracé, avec un trou autour du canvas,
  puis disparaît avant la validation. La confirmation s'affiche deux secondes,
  puis la fenêtre se referme.
- Le tracé est envoyé en une seule passe, instantanée. Si tu reprends la main et
  signes toi-même, tu peux fermer la fenêtre : CheckMate vérifie l'émargement et
  enregistre la présence au lieu de signaler une erreur.
- Dès que la signature démarre, une petite fenêtre sans barre de titre passe au
  premier plan et affiche l'attente sans voler le clavier. Elle s'ouvre même si
  le tableau de bord est fermé et l'icône seule tourne. Elle enchaîne sur le
  résultat, coche verte si la signature est passée, croix rouge avec le motif en
  cas d'échec, puis se referme après quelques secondes. Le tableau de bord garde
  la même animation.
- Si la detection HTTP échoue ou rencontre un blocage, CheckMate prévient et
  réessaie au cycle suivant. Aucun navigateur ne reste ouvert pendant l'attente.
- Une fois signé sur un créneau, CheckMate ne vérifie plus rien jusqu'au créneau
  suivant.

La fenêtre affiche un compte à rebours. Si personne ne répond avant la fin du
délai, rien n'est signé : la fenêtre se ferme et une notification critique
« Émargement raté » s'affiche. Fermer la fenêtre sans choisir compte aussi comme
une absence de réponse. La demande peut revenir après le délai de nouvelle
tentative configuré. Ces deux délais se règlent dans `[watcher]` avec
`confirm_timeout` et `prompt_retry`.

## Notifications de notes

CheckMate peut aussi surveiller tes notes CESAR. Cette veille est indépendante
des créneaux d'émargement : elle continue hors des heures de cours, pendant les
vacances et pendant l'attente du prochain créneau.

Par défaut, CheckMate vérifie au début de chaque créneau, puis 2 heures plus
tard. Hors créneau, il vérifie toutes les 3 heures. Quand une note apparaît,
une notification indique le cours, la note, la catégorie CESAR et la date de
détection.

- Après une erreur réseau ou une session CESAR expirée, la vérification suivante
  attend 5 minutes, puis 10, 20… sans dépasser 3 heures. Ces erreurs ne
  déclenchent pas de notification : seules les nouvelles notes en produisent.
- Si le service de notification du bureau est indisponible, la note reste en
  attente et CheckMate réessaie plus tard (de 5 minutes à 1 heure), sans
  renvoyer les notes déjà affichées.
- Au premier lancement, les notes déjà présentes sont mémorisées sans
  notification, pour ne pas envoyer tout l'historique d'un coup.
- Si l'ordinateur était éteint, les notes publiées entre-temps sont comparées au
  dernier état enregistré. Elles sont notifiées au démarrage suivant, dès que la
  session utilisateur est ouverte.
- Après une veille ou une hibernation, une vérification immédiate est lancée au
  réveil.
- Si le mode "Ne pas déranger" de Windows est actif, le toast peut rester dans le
  centre de notifications jusqu'au déverrouillage.

Les réglages sont dans `[grades]` :

```toml
[grades]
# false = aucune veille des notes.
enabled = true
# Rythme pendant un créneau : au début, puis après ce délai (minimum 60 s).
slot_interval = 7200
# Rythme hors créneau et plafond du backoff après une erreur (minimum 60 s).
outside_interval = 10800
# Page CESAR personnelle des notes. Ne pas pointer vers une page de classe.
path = "/mes-notes"
# Catégorie de notes à suivre (filtre sur le libellé de l'onglet CESAR).
# Vide = catégorie actuellement active. Exemple : "CAMPUS".
grade_scale = ""
# true = notifier aussi les notes présentes au premier lancement.
notify_existing = false
```

Quand CESAR propose plusieurs catégories de notes (par exemple deux campus),
`grade_scale` permet de n'en suivre qu'une. CheckMate sélectionne l'onglet
correspondant avant de lire les notes ; sans ce réglage, il lit l'onglet
actuellement affiché.

Pour vérifier sans attendre :

```bash
checkmate grades list     # affiche les notes lues, sans modifier l'état
checkmate grades check    # compare et notifie les nouvelles notes
checkmate grades history  # affiche les notes déjà détectées
```

Les notes détectées sont conservées dans `state.json` et affichées dans la carte
« Dernières notes » du tableau de bord, avec les cinq plus récentes. Elles ne
quittent pas l'ordinateur et n'apparaissent pas dans les logs.

Selon la présentation de CESAR, CheckMate lit les tableaux de notes ou, quand la
page affiche des cartes UV/matière, les moyennes `Moyenne :`. La moyenne du
groupe n'est jamais utilisée comme note personnelle. Dans ce second cas, la
notification porte sur la moyenne de l'UV ou de la matière, pas sur chaque
évaluation individuelle.

La notification peut afficher le cours et la note sur l'écran verrouillé ou dans
le centre de notifications. Désactive les notifications ou l'aperçu de l'écran
verrouillé si ton écran peut être vu par quelqu'un d'autre.

Garde `path = "/mes-notes"` : cette page est personnelle. Une page de classe
pourrait exposer les notes d'autres élèves.

## Tableau de bord et icône

Le raccourci "CheckMate" ouvre le tableau de bord : état de la surveillance,
créneau en cours, prochaine ouverture, compteurs, dernière signature. Il permet
d'ouvrir les paramètres, tester la notification, vérifier les mises à jour,
ouvrir les logs ou quitter.

![Tableau de bord de CheckMate](assets/dashboard.png)

Une icône apparaît dans la zone de notification Linux et Windows. Elle change
de couleur selon l'état : active, hors créneau, créneau signé, attente ou
erreur. Son menu propose d'ouvrir le tableau de bord, de reconfigurer, de tester
la notification, de vérifier les mises à jour et de quitter. Sous Windows, un
double-clic sur l'icône ouvre le tableau de bord.

Les notifications sont affichées par le composant natif. Une notification
identique remplace la précédente au lieu de s'empiler. Si le service de
notification du bureau est absent, CheckMate affiche une fenêtre d'information
et l'indique dans `checkmate-native.log`, sans bloquer la surveillance.

Un seul CheckMate tourne à la fois. Relancer le raccourci ne démarre pas un
second moteur : la fenêtre déjà ouverte revient au premier plan. Quitter ou
arrêter le service ferme le navigateur et l'icône, sans laisser de processus en
arrière-plan.

## Modifier la configuration

Depuis le tableau de bord, clique sur "Paramètres", puis sur la section à
modifier. L'assistant s'ouvre dans une fenêtre CheckMate. Un bandeau propose de
redémarrer CheckMate pour appliquer les changements.

Pour revenir au tableau de bord depuis une section en cours de modification,
clique sur "Quitter" en haut de l'assistant ou appuie sur Échap. Si des
modifications ne sont pas encore enregistrées, une confirmation propose de
rester, d'enregistrer et quitter, ou de quitter sans enregistrer. Le bouton
"Retour" ramène à l'étape précédente et quitte aussi l'assistant depuis le
premier écran.

En terminal, sur Linux :

```bash
checkmate-ui --setup
```

Le changement de mot de passe et de signature passe par le même assistant.
L'emplacement du fichier de configuration s'affiche avec :

```bash
checkmate config path
```

La detection se configure dans `[watcher]` :

```toml
[watcher]
transport = "http"
http_cookies_file = "~/.local/share/checkmate-watcher/http-cookies.json"
```

La detection est HTTP, sans Chromium ouvert pendant la surveillance. Le fichier
de cookies contient la session CESAR : ne le partage pas et ne le supprime pas
pendant un créneau.

Les sélecteurs CESAR peuvent aussi être corrigés à distance depuis un fichier
JSON HTTPS du dépôt. CheckMate le valide, le met en cache et l'utilise en priorité
par rapport aux sélecteurs locaux. En cas de panne réseau, le cache local puis
les valeurs locales sont utilisés. Pour désactiver ce mécanisme :

```bash
export CHECKMATE_REMOTE_SELECTORS=0
```

Pour créer une archive de diagnostic sans secret :

```bash
checkmate support-bundle
```

Pour marquer le créneau courant comme signé à la main sur CESAR, sans attendre
la détection automatique :

```bash
checkmate mark-signed
```

## Moteur et commandes

Depuis la version 1.0, le binaire `checkmate` porte le moteur : surveillance,
configuration, état, journaux, trousseau et mises à jour. Le binaire
`checkmate-ui` porte le tableau de bord, l'icône et les notifications. Aucun
interpréteur Python n'est livré.

Le mot de passe est stocké dans le trousseau du système : Secret Service sous
Linux, Credential Manager sous Windows. S'il est absent ou verrouillé, CheckMate
utilise un fichier local chiffré et limité aux permissions `600` dans le dossier
de données. Ce repli protège contre une lecture accidentelle, pas contre un
attaquant qui exécute déjà du code sous ton compte. Aucun mot de passe n'est
écrit dans les journaux.

Commandes utiles :

```bash
checkmate config show
checkmate config path
checkmate config channel beta
checkmate state show
checkmate update check
checkmate run --once
checkmate notes
checkmate support-bundle
```

`checkmate run` lance la surveillance, l'icône et la fenêtre du tableau de bord ;
`--once` fait un seul cycle sans icône ni fenêtre. Le code 3
signale une mise à jour obligatoire ; si GitHub est injoignable, CheckMate
démarre normalement. `--dry-run` détecte sans signer et `--auto` signe sans
confirmation.

`checkmate status` affiche le canal, le planning et les compteurs sans ouvrir de
fenêtre. `checkmate self-test` vérifie la configuration, la signature et la
session CESAR sans signer. `checkmate migrate` sauvegarde les fichiers d'une
installation `0.7.x` avant la première écriture Rust ; `--rollback` restaure la
dernière sauvegarde. `checkmate-ui --headless` affiche l'état lu depuis l'API
locale, sans créer de fenêtre.

## Messages de l'équipe

Le mainteneur peut diffuser un court message à toutes les installations :
annonce, panne CESAR, clin d'œil. CheckMate regarde ce canal au démarrage puis
toutes les 5 minutes, et notifie seulement les messages qu'il n'a pas encore
montrés. Un message déjà affiché ne revient pas après un redémarrage.

Le canal est public et ne transmet aucune donnée personnelle : l'application ne
fait que lire la liste des messages. Pour le couper :

```toml
[broadcast]
enabled = false
```

ou avec la variable d'environnement `CHECKMATE_BROADCAST=0`.

## Mises à jour

CheckMate vérifie les nouvelles versions au démarrage et affiche une
notification avec le lien de téléchargement, une seule fois par version. Si la
release stable possède un micro-résumé, la notification explique aussi pourquoi
la mettre à jour. Le même résumé apparaît dans la CLI et le tableau de bord.

### Vérifier et installer

Depuis le tableau de bord, clique sur "Vérifier les mises à jour", puis sur
"Installer X.Y.Z". En terminal :

```bash
checkmate update check
checkmate update now --yes
```

CheckMate télécharge le paquet, vérifie sa somme SHA256 et l'installe en
arrière-plan. La configuration et la signature sont conservées.

Le canal `stable` ne reçoit que les versions stables, le canal `beta` reçoit les
betas et les release candidates. Une version installée n'est jamais rétrogradée
automatiquement.

Depuis une version `0.7.x`, la configuration, la signature, l'état et le mot de
passe du trousseau sont conservés. Sous Windows, l'installeur supprime l'ancien
bundle Python avant d'installer les binaires Rust. Sous Linux, l'ancien dossier
`~/.local/share/checkmate-watcher` peut garder des fichiers Python inutilisés à
côté des données : ils ne sont plus lus par le moteur Rust.

### Revenir à la version précédente

Une mise à jour n'efface ni `config.toml`, ni la signature, ni l'état. Pour
revenir en arrière après une régression, réinstalle l'archive ou l'installeur de
la version précédente depuis la page des releases : la configuration déjà
présente est relue. Sous Linux, le service redémarre sur les binaires restaurés ;
sous Windows, l'installeur ferme puis relance l'application. Les sauvegardes
`*.bak-*` créées par `checkmate migrate` restent disponibles pour restaurer les
fichiers d'une installation antérieure.

### Nouveautés après une mise à jour importante

Après une release stable majeure ou mineure, ou lors du passage d'une beta ou
d'une release candidate à sa version stable, CheckMate ouvre le tableau de bord
et affiche une fenêtre animée avec les nouveautés. Le résumé explique les
changements en langage simple et présente les gains mesurés avec leur contexte.
Les betas n'ouvrent pas cette fenêtre. Une release candidate peut l'ouvrir pour
annoncer une nouvelle version majeure.

Le résumé est livré avec l'application, pas téléchargé depuis GitHub. Les simples
correctifs n'ouvrent pas cette fenêtre. Une fois fermée, elle ne réapparaît pas au
redémarrage suivant. Le bouton "Voir les notes complètes" ouvre la release GitHub.

Les comparaisons de latence et de mémoire utilisent des valeurs qui évoluent et
des barres qui se réduisent pour rendre le gain immédiatement lisible.

La fenêtre se ferme avec "C'est parti", la croix ou la touche Échap. Elle est
utilisable au clavier et respecte le réglage système de réduction des animations.

### Choisir le canal stable ou beta

Par défaut, le canal suit la version installée : une version stable utilise le
canal stable, une version beta utilise le canal beta. Une valeur explicite dans
la configuration reste prioritaire. Le tableau de bord affiche le canal à côté
de la version.

Pour recevoir les betas, coche "Recevoir les mises à jour beta" ou configure :

```toml
[updates]
channel = "beta"
```

Pour revenir aux versions stables, décoche la case ou remets
`channel = "stable"`. Si tu es déjà sur une beta, tu restes sur cette version :
les prochaines betas ne sont plus proposées, mais CheckMate ne retourne jamais
automatiquement à une version stable plus ancienne. La prochaine version stable
plus récente te sera proposée.

L'ancienne clé `include_prerelease = true` reste acceptée et équivaut à
`channel = "beta"` si `channel` est absent.

### Mise à jour obligatoire

Si une release impose une version minimale, CheckMate ne démarre pas la
surveillance et ne signe rien. Le tableau de bord affiche un bandeau rouge
avec la raison et un bouton pour installer la version exigée. L'icône passe en
« attention requise ». En terminal, `checkmate run --once` sort avec le code 3.

Le tableau de bord reste disponible pour installer la mise à jour, consulter
les logs ou quitter. Si GitHub est injoignable, le contrôle échoue ouvert :
CheckMate ne se bloque pas à cause d'une panne réseau.

### Migration intermédiaire

Certaines versions doivent être installées dans l'ordre pour migrer un format
de données. Dans ce cas, le tableau de bord affiche un bandeau orange
"Migration intermédiaire requise" avec la raison et la version à installer en
premier.

Clique sur "Installer X.Y.Z" pour appliquer cette migration. Après le
redémarrage, CheckMate indique l'étape suivante si nécessaire. Plusieurs
migrations peuvent donc s'enchaîner une par une. Le retour arrière sous une
version qui a migré les données n'est pas garanti.

## Vérifier l'installation

```bash
checkmate self-test --notify
```

Le diagnostic vérifie la configuration, la signature, le navigateur, le
trousseau, le démarrage automatique, le planning et le dossier de données.
Sur Windows, relance le raccourci "CheckMate" et utilise "Tester la
notification" dans les paramètres.

Le chemin de la configuration s'affiche avec :

```bash
checkmate config path
```

Les logs se lisent avec :

```bash
journalctl --user -u checkmate-watcher -f
```

Sous Windows : `%LOCALAPPDATA%\checkmate-watcher\Logs\checkmate-watcher.log`.

## Désinstallation

**Windows** : Paramètres, Applications, CheckMate, Désinstaller. Le démarrage
automatique est supprimé. La configuration et la signature restent dans
`%LOCALAPPDATA%\checkmate-watcher` si tu veux les supprimer à la main.

**Linux** :

```bash
systemctl --user disable --now checkmate-watcher
rm ~/.config/systemd/user/checkmate-watcher.service
rm -rf ~/.local/share/checkmate-watcher
rm -rf ~/.config/checkmate-watcher
```

## Statistiques anonymes

CheckMate compte les installations et les signatures avec un identifiant
aléatoire, sans aucune donnée CESAR. Pour couper ces envois :

```toml
[analytics]
enabled = false
```

ou lance l'application avec `CHECKMATE_ANALYTICS=0`. Voir la
[page vie privée](vie-privee.md).

## Limites

- La machine doit être allumée et la session ouverte. En veille, la reprise est
  détectée en quelques minutes.
- Si CESAR ajoute une validation supplémentaire (2FA, captcha), la connexion
  automatique échouera et le self-test le signalera.
- Une mise à jour de CESAR peut casser les sélecteurs. Les logs indiquent alors
  qu'aucun bouton n'est trouvé.
- CheckMate signe à ta place, avec ta signature, uniquement si tu es présent.
  Ne l'utilise pas pour falsifier une présence : l'auteur n'est pas responsable
  de ce qui est fait avec le logiciel.
