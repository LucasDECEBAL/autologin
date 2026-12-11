# Architecture de CheckMate 1.0

Cette page décrit l'application livrée par les releases 1.0 : les deux binaires
Rust `checkmate` et `checkmate-ui`, le déroulé d'un cycle de surveillance et les
frontières entre les composants. Elle sert de carte avant de lire le code.

Le code applicatif est entièrement Rust dans `rust/` ; l'émulateur CESAR de
test reste en Python dans `emulator/`. L'historique de la réécriture est
consigné dans [migration-rust.md](migration-rust.md).

## Vue d'ensemble

Les releases publient deux binaires :

- `checkmate` porte le moteur : configuration, planning, detection HTTP,
  signature CDP, état, journaux, trousseau, mises à jour et API locale ;
- `checkmate-ui` porte la fenêtre GPUI, l'icône de zone de notification, les
  notifications natives et le démarrage automatique.

Le moteur tourne en un seul processus. Aucun service CheckMate n'intervient dans
la surveillance : le seul réseau sortant va vers CESAR, vers l'API GitHub des
releases, vers le compteur de statistiques anonymes si `[analytics]` reste actif,
et vers les messages diffusés si `[broadcast]` reste actif.

## Crates

| Crate | Role |
|------|------|
| `checkmate-core` | logique pure : configuration, planning, décisions de boucle, detection du calendrier, état, politique de mise à jour, signature, notes de version |
| `checkmate-platform` | système : session HTTP CESAR, cookies, boucle, journaux, trousseau, autostart, notifications, icône, migration, API locale, mises à jour |
| `checkmate-browser` | Chrome for Testing, CDP, tracé de la signature, overlay, confirmation et diagnostics |
| `checkmate-cli` | analyse des commandes, commandes de service, intégrations système et binaires `checkmate` et `checkmate-ui` |
| `checkmate-ui` | coquille GPUI : tableau de bord, assistant, fenêtres modales et lecteur de l'API locale |

`checkmate-core` ne dépend ni du réseau ni de l'horloge : les décisions y sont
testables avec des entrées explicites. `checkmate-platform` assemble ces
décisions avec le système réel.

## Déroulé d'un cycle

```
checkmate run
  |
  |-- charge config.toml et fusionne les sélecteurs distants
  |-- sauvegarde puis marque une installation 0.7.x migrée
  |-- ouvre state.json, acquiert l'instance unique
  |-- démarre l'API locale et checkmate-ui --tray
  |-- évalue la politique de mise à jour
  |     REQUIRED au-dessus de la version locale -> mode bloqué, run --once code 3
  |     sinon -> annonce la migration éventuelle et poursuit
  |-- hors plage, créneau signé ou absent -> publie l'instantané puis attend
  |
  v
boucle toutes les poll_interval secondes
  |
  |-- relit state.json (une commande externe peut l'avoir modifié)
  |-- vérifie que l'icône tourne, la relance sinon
  |-- publie l'instantané pour /api/status
  |-- hors plage ou créneau terminé -> ferme la session et attend
  |-- ouvre la session HTTP CESAR si besoin
  |-- check() -> AttendanceSignal | None
  |     erreur -> compteur, notification au plus toutes les 15 min, nouvelle tentative au cycle suivant
  |-- signal déjà traité (dedupe_ttl) -> ignorer
  |-- plan_signal() : dry-run, auto, ou confirmation utilisateur
  |     PRESENT -> sign
  |     ABSENT  -> marque le créneau terminé avec le motif absent
  |     SIGNATURE MANUELLE -> marque le créneau terminé
  |     SANS REPONSE -> repropose après prompt_retry
  |-- signature CDP : Chrome for Testing, cookie de session, tracé, encre,
  |     overlay, confirmation, diagnostics
  |-- succès -> state.mark(), compteurs, notification
  v
attendre poll_interval puis recommencer
```

Le moteur s'arrête proprement sur SIGTERM et SIGINT. L'arrêt ferme l'API locale,
l'icône et le navigateur, sans laisser de processus en arrière-plan.

## Detection CESAR

La detection est HTTP : `checkmate-platform::cesar_http` suit le formulaire de
connexion, conserve les cookies dans `http-cookies.json` en permissions `600`,
puis lit les attributs du calendrier dans la réponse du tableau de bord. Aucun
Chromium n'est ouvert pendant l'attente.

Une erreur de transport, un calendrier absent ou un challenge est journalisé et
réessayé au cycle suivant. Il n'existe pas de second moteur de detection dans un
navigateur.

Les sélecteurs CESAR peuvent être corrigés à distance depuis un fichier JSON
HTTPS du dépôt. Seules des listes de sélecteurs non vides sont acceptées, sans
URL ni JavaScript. Le fichier validé est mis en cache ; en cas de panne réseau,
le cache local puis les valeurs locales sont utilisés. La variable
`CHECKMATE_REMOTE_SELECTORS=0` désactive ce mécanisme.

## Veille des notes

`checkmate-core::grades` lit `/mes-notes` avec la même session HTTP que
l'émargement. Quand CESAR rend des tableaux, il extrait les lignes, la colonne
« Note » et le titre de cours le plus proche. Quand la page rend des cartes ou
accordéons, il lit les blocs `Moyenne :` associés au titre UV/matière, ignore
`Moyenne du groupe` et les états vides « Aucune note pour cette matière ».

Quand CESAR expose plusieurs catégories de notes (grade scales), les onglets
Live sont lus dans la page. Si `[grades] grade_scale` est renseigné, CheckMate
envoie l'action `changeGradeScale` au composant `StudentGradeScalesComponent`
avec les propriétés et le checksum de la page, puis lit le fragment renvoyé.
Sans ce réglage, seule la catégorie active est lue. Les propriétés Live
contiennent l'identifiant étudiant et les notes : elles restent en mémoire et ne
sont jamais journalisées.

L'instantané `grades` de `state.json` conserve les clés déjà vues et les 50
dernières notes détectées. L'historique est exposé à l'interface native et
rempli au premier passage sans notification. Les textes stockés sont bornés et
les lignes de journal du module `notes` ne contiennent que des compteurs.

Le planificateur `checkmate-platform::grades_io::Monitor` suit le créneau
courant : vérification au début, puis après `slot_interval` (2 h par défaut).
Hors créneau, il vérifie toutes les `outside_interval` (3 h par défaut). Un
réveil après veille ou hibernation, détecté par un saut d'horloge murale,
déclenche une vérification immédiate. Après une erreur réseau ou de session, le
délai double à partir de 5 minutes, plafonné à `outside_interval` ; aucune
notification d'erreur n'est émise.

Chaque entrée d'historique porte un drapeau `notified`. Une notification qui
échoue (service de bureau indisponible) laisse les entrées en attente ; le
watcher réessaie avec un backoff de 5 minutes à 1 heure et marque les entrées
une fois l'envoi réussi. Les anciennes entrées sans ce champ sont considérées
comme notifiées pour éviter de renvoyer tout l'historique.

La notification reprend la matière (UV ou évaluation), la note, la catégorie
CESAR et la date de détection. Le corps est plafonné à cinq lignes de notes.

## Signature CDP

`checkmate-browser` télécharge et épingle une version de Chrome for Testing avec
son SHA-256, puis la lance par CDP avec un profil dédié. La matrice de versions
et les prérequis sont dans
[compatibilite-navigateurs.md](compatibilite-navigateurs.md).

- **Session** : après la detection HTTP, le moteur transmet la valeur de
  `PHPSESSID` à la session navigateur, qui la pose avant la navigation. La
  valeur ne passe jamais par un journal ni par un message d'erreur.
- **Tracé** : chaque point est rejoué en événements souris et pointeur, avec des
  coordonnées explicites. L'encre est mesurée avant et après ; un tracé réduit à
  un point ou à une ligne est refusé. Si la librairie du site ignore les
  événements DOM, le tracé est rejoué par `Input.dispatchMouseEvent`.
- **Overlay** : un décor non interactif est découpé autour du canvas, donc aucun
  clic n'est intercepté. Il suit le tracé puis est retiré avant la validation.
- **Confirmation** : un texte de succès est reconnu accents compris. Un texte
  différent est un échec. Le bouton d'émargement doit disparaître, sinon la page
  est rechargée une fois pour vérifier qu'il a été retiré.
- **Reprise** : un navigateur fermé avant le clic de confirmation déclenche une
  seule nouvelle tentative. Après le clic, aucune seconde signature n'est
  envoyée : le cycle suivant tranche et la clé de déduplication empêche un
  doublon.
- **Diagnostics** : `diagnostics/signature-AAAAMMJJ-HHMMSS-micro/` contient
  `diagnostic.json`, `canvas.png` et `page.png`. Le JSON ne contient ni cookie,
  ni mot de passe, ni valeur du champ caché. Seules les cinq dernières
  tentatives sont conservées.

## État et déduplication

`state.json` conserve :

- les clés d'émargements déjà traités, avec TTL (`dedupe_ttl`) ;
- les créneaux déjà signés, pour ne pas relancer la surveillance avant le
  suivant, même après un redémarrage ;
- des compteurs et dates pour le tableau de bord.

Un émargement sans réponse n'est pas marqué : il revient après `prompt_retry`.
Répondre "Absent" marque le créneau comme terminé avec le motif `absent` : la
surveillance reprend au créneau suivant, même après un redémarrage.
`checkmate mark-signed` marque le créneau courant comme signé à la main.


Les ?critures de notes repartent de la derni?re version du disque avant de remplacer uniquement la cl? `grades`. Un marquage d'?margement concurrent n'est donc pas ?cras?, et le fichier est remplac? atomiquement par un temporaire voisin.
## Interface et API locale

La fenêtre est une coquille GPUI. Le moteur sert une API locale limitée à
`127.0.0.1`, protégée par un jeton et publiée dans `runtime.json` :

- `GET /api/status` rend l'instantané affiché par le tableau de bord ;
- `POST /api/action` couvre `quit`, `configure`, `test-notification`,
  `check-update`, `install-update`, `dismiss-release`, `open-logs` et
  `set-channel`.

`checkmate-ui` lit cette API, ne modifie jamais directement `config.toml` ni
`state.json`, et ne dépend pas de `checkmate-cli`. `checkmate-ui --headless` ou
`CHECKMATE_HEADLESS=1` lit l'API sans créer de fenêtre ; `--check` sort en erreur
si le service est absent.

La confirmation d'émargement est une fenêtre GPUI séparée, lancée par le moteur
avec `checkmate-ui --confirm --app-name ... --label ... --timeout ...`. Elle
affiche le créneau, le compte à rebours et les trois réponses. Le code de sortie
porte la réponse : `10` présent, `2` absent, `3` signature manuelle, `4` sans
réponse, `1` fenêtre indisponible. Le code `0` n'est pas accepté : il peut venir
d'une interface trop ancienne qui ne comprend pas `--confirm`. Le moteur attend
le processus avec cinq secondes de marge, l'arrête si nécessaire, puis retombe
sur la boîte système quand la fenêtre n'a pas pu s'ouvrir. La fenêtre est de type
`PopUp`, sans barre de titre native, et suit le thème clair ou sombre de Windows.

Le retrait de `runtime.json` et de l'API locale est prévu une fois la lecture
native de l'état en place, avec un test de contrat avant suppression.

## Onboarding

L'assistant GPUI est natif (`checkmate-ui --setup`, module `native_setup` dans
`checkmate-ui`). Il ne dépend plus de `setup_server.py` ni d'un service Python
local. En cas de besoin, la configuration reste éditable à la main dans
`config.toml` à partir de `config.example.toml`.

## Mises à jour

`checkmate-core::updates` interroge les releases GitHub et filtre les candidates
selon `updates.channel` (`stable` ou `beta`). Le canal `beta` accepte les betas
et les release candidates. Le canal explicite de la configuration reste
prioritaire ; sans valeur explicite, il suit la version installée.

Chaque release peut porter deux marqueurs dans son corps, ajoutés en tête par le
workflow de release :

```
CHECKMATE-MIGRATION: 0
CHECKMATE-REQUIRED: 0
```

`0` signifie non applicable. Sinon, la valeur est une raison courte conservée
dans `Release.migration_reason` ou `Release.required_reason`.

`update_policy()` produit un `UpdatePolicy` qui contient :

- `latest` : la version la plus récente du canal courant ;
- `required` : la release `REQUIRED` la plus récente au-dessus de la version
  locale ;
- `migration` : la première release `MIGRATION` au-dessus de la version locale ;
- `available` : vrai si `latest` est plus récente que la version locale ;
- `install_target` : `migration` si une étape intermédiaire existe, sinon
  `latest` si une mise à jour est disponible.

Au démarrage, le moteur évalue cette politique avant d'ouvrir CESAR. Si
`required` existe, la surveillance ne démarre pas : notification, icône en
attention requise, tableau de bord en mode bloqué et code de sortie 3 pour
`run --once`. L'installation et l'arrêt restent accessibles depuis le tableau de
bord. Une erreur réseau ou une vérification désactivée laisse l'application
fonctionner.

`checkmate update now --yes` télécharge `install_target`, vérifie le SHA256, puis
délègue l'installation à un processus détaché : installeur Inno sous Windows,
script shell sous Linux. Une migration est donc installée avant la cible finale.
Après redémarrage, elle sort de la fenêtre de mise à jour et l'étape suivante
peut être proposée.

`release_notes.json` compare la version précédente à la version courante. Une
release stable majeure ou mineure, une release candidate d'une nouvelle version
majeure ou mineure, ou le passage d'une beta ou d'une release candidate à sa
version stable, avec un résumé présent dans le fichier embarqué, ouvre la fenêtre
des nouveautés. Les betas seules ne l'ouvrent pas. La version lancée et la
version fermée sont conservées dans `state.json`. Le champ `teaser` fournit un
micro-résumé ajouté aux notes GitHub avec le marqueur `CHECKMATE-SUMMARY`.

Côté publication, `.github/release-markers.txt` porte les deux valeurs de la
prochaine release. Le workflow refuse un marqueur absent ou vide. Un marqueur
non nul passe par l'environnement GitHub `release-manual`, qui exige une
approbation humaine. Les valeurs `0`/`0` passent par `release-auto`. La
configuration exacte des environnements est documentée dans
[`CONTRIBUTING.md`](../../CONTRIBUTING.md#environnements-github-de-publication).

## Empaquetage

- Linux : `packaging/build-linux.sh` produit
  `CheckMate-linux-<version>.tar.gz` avec les deux binaires, `LICENSE`,
  `README.md`, `config.example.toml`, la documentation et un `install.sh` qui
  copie les binaires dans `~/.local/bin` et active l'unité systemd utilisateur.
  Aucun fichier Python n'est embarqué et l'archive est refusée si un `.py` y
  apparaît.
- Windows : `packaging/build-windows.ps1` compile les deux binaires, les
  rassemble avec l'icône, la licence et le README, puis appelle Inno Setup.
  `packaging/checkmate.iss` installe les raccourcis, l'entrée `Run` et
  l'autostart. `packaging/verify-installer.ps1` vérifie l'installation puis la
  désinstallation silencieuse en CI.

L'unité systemd utilisateur garde le nom `checkmate-watcher.service` et lance
`checkmate run --config ...`. L'entrée Windows `CheckMate` de
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` lance la même commande.

## Frontière de sécurité

- Le mot de passe ne passe jamais dans les logs ; il vient du trousseau ou de
  `CHECKMATE_PASSWORD`.
- Le fichier `http-cookies.json` contient la session CESAR, est limité aux
  permissions `600` et n'est jamais affiché dans les logs ou les notifications.
- Les serveurs locaux n'écoutent que sur `127.0.0.1` et exigent un jeton.
- La signature est stockée en points, pas en image.
- Aucun secret n'est écrit dans la configuration par défaut.

## Interface native GPUI

### Version épinglée

`gpui` est déclaré dans `rust/Cargo.toml` avec une version exacte, `=0.2.2`, et
jamais une branche ni `main`. Les features dépendent de la cible :

| Cible | Features | Raison |
|---|---|---|
| Linux, FreeBSD | `font-kit`, `x11`, `wayland` | les deux serveurs d'affichage |
| Windows | `font-kit`, `windows-manifest` | manifeste DPI et exécution |
| macOS | `font-kit` | backend natif |

`libc` est verrouillé à `0.2.189` et `mio` à `1.2.4` dans `rust/Cargo.lock`. La
raison est une incompatibilité transitive : `gpui 0.2.2` tire `xattr 0.2.3`, qui
utilise `libc::ENOATTR`, retiré des définitions Linux dans `libc 0.2.190` ; et
`mio 1.2.5` exige justement `libc >= 0.2.190`. Les deux verrous disparaîtront
avec une version de GPUI qui ne dépend plus de cette combinaison.

### Procédure de montée

1. Changer la version dans `rust/Cargo.toml`, jamais la source git.
2. `cargo update -p gpui` puis vérifier `cargo tree -p checkmate-ui`.
3. `cargo test` : les tests `gpui::test` couvrent le tableau de bord, les cinq
   étapes de l'assistant et les fenêtres modales.
4. Comparer les captures textuelles de `rust/crates/checkmate-ui/tests/` avec le
   rendu courant. Une différence inattendue est un échec, pas une mise à jour
   automatique.
5. Vérifier la matrice : Linux X11, Linux Wayland, Windows, puis macOS
   manuellement. La CI couvre Linux et Windows, macOS reste manuel jusqu'à la
   tranche T7.
6. Vérifier le mode sans fenêtre : `CHECKMATE_HEADLESS=1 cargo run -p
   checkmate-cli --bin checkmate-ui` ne doit créer aucune fenêtre ni paniquer.
7. Consigner la version et les écarts dans cette section.

### Lancement

La fenêtre est lancée par la commande `checkmate-ui` ou par le raccourci du menu
Démarrer. L'assistant s'ouvre avec `checkmate-ui --setup`. Le moteur démarre
`checkmate-ui --tray` après l'API locale et le relance s'il s'arrête. La
confirmation d'émargement est une fenêtre séparée ouverte avec
`checkmate-ui --confirm`.

### Accessibilité

GPUI 0.2.2 n'expose aucune API d'accessibilité : pas de rôle, pas de libellé de
lecteur d'écran. La coquille fournit donc une navigation clavier complète, un
ordre de tabulation explicite, des raccourcis, la fermeture par Échap et des
libellés internes vérifiables par test. La confirmation d'émargement suit le
même principe : Tab parcourt les trois choix, Entrée valide et Échap ferme sans
réponse. L'exposition aux lecteurs d'écran est bloquée en amont et suivie dans
[#163](https://github.com/MattiaPARRINELLO/autologin/issues/163).

### Mode sans fenêtre

`checkmate-ui --headless` ou `CHECKMATE_HEADLESS=1` ne crée aucune fenêtre : le
binaire lit `runtime.json`, affiche un résumé et sort. `--check` ajoute un code
de sortie non nul si le service local est absent. Sans ces drapeaux, la fenêtre
est créée à la demande, détruite à la fermeture, et le processus rend le GPU en
sortant ; le moteur continue de tourner, donc une nouvelle ouverture ne
redémarre rien. Le mode sans fenêtre s'applique aussi à la confirmation :
`checkmate-ui --confirm` rend un code d'indisponibilité sans s'ouvrir, et le
moteur utilise son repli système.

GPUI 0.2.2 n'expose pas d'icône de fenêtre. L'icône partagée reste
`watcher/assets/checkmate.png`, référencée par l'installeur, et son intégration
système est portée par l'icône de barre d'état.
