# Architecture du watcher

Cette page decrit l'application Python de `watcher/` : ses modules, le flux d'un
cycle de surveillance et les frontieres entre les composants. Elle sert de carte
avant de lire le code.

## Vue d'ensemble

Le watcher est un processus unique qui :

1. charge la configuration TOML et la signature ;
2. decide si la surveillance est autorisee par le planning ;
3. detecte les emargements en HTTP leger avec `curl_cffi`, ou dans Chromium en
   repli ;
4. demande confirmation a l'utilisateur quand un emargement apparait ;
5. ouvre Chrome uniquement pour signer, memorise l'emargement traite et attend
   le cycle suivant ;
6. expose un tableau de bord local (HTTP sur `127.0.0.1`) et une icone de
   notification tant qu'il tourne.

Aucun service CheckMate n'intervient dans la surveillance : le seul reseau
sortant va vers CESAR, vers l'API GitHub des releases si les mises a jour sont
activees, vers le compteur de statistiques anonymes si `[analytics]` reste
active, et vers les messages diffuses si `[broadcast]` reste active.

## Carte des modules

| Module | Role |
|--------|------|
| `cli.py` | point d'entree `checkmate-watcher` : commandes `run`, `setup`, `status`, `self-test`, `update`, `support-bundle`, etc. |
| `watcher.py` | boucle de surveillance `run_loop`, orchestration des decisions et des signatures |
| `cesar.py` | `CesarSession` : navigation Playwright allégée, connexion, detection de l'emargement, trace de la signature |
| `http_session.py` | `HttpCesarSession` : login CSRF/CVEC, detection HTTP, cookie partage et signature a la demande |
| `browser.py` | choix du navigateur : config, Chromium de Playwright, navigateur systeme |
| `config.py` | chargement et validation du TOML (`[cesar]`, `[watcher]`, `[schedule]`, `[notifications]`, `[updates]`, `[selectors]`) |
| `remote_selectors.py` | correction des selecteurs CESAR à distance, validation stricte et cache local |
| `schedule.py` | plages horaires, creneau courant, prochaine ouverture |
| `signature.py` | lecture, mise a l'echelle et sauvegarde des points de signature |
| `notifications.py` | notifications bureau et fenetre de confirmation, par plateforme |
| `credentials.py` | mot de passe dans le trousseau systeme quand il est disponible |
| `state.py` | etat persistant : emargements traites, creneaux signes, compteurs |
| `local_http.py` | socle HTTP commun : ecoute locale, jeton, en-tetes de securite, lecture JSON |
| `status_server.py` | serveur HTTP local du tableau de bord (`/api/status`, `/api/action`) et fichier `runtime.json` |
| `status_ui.py` | page HTML du tableau de bord |
| `status_data.py` | construction de l'instantane affiche par le tableau de bord |
| `setup_server.py` | serveur HTTP local de l'onboarding Python, repli des paquets 0.x sans binaire natif |
| `setup_ui.py` | page HTML de l'onboarding |
| `window.py` | fenetre native pywebview, avec repli navigateur |
| `tray.py`, `sni.py` | icone de notification : `pystray` et StatusNotifierItem Linux |
| `autostart.py` | service systemd utilisateur ou tache planifiee Windows |
| `updates.py` | lecture des releases GitHub, marqueurs de release, canal, version minimale et migration |
| `release_notes.py` | resumes versionnes des nouveautés et micro-resumes affiches après les mises a jour stables majeures ou mineures |
| `analytics.py` | compteurs d'usage anonymes : installation et signature |
| `broadcast.py` | messages diffuses par le mainteneur, derniers vus retenus dans l'etat |
| `self_update.py` | installation de la cible de mise a jour par un processus detache |
| `support.py` | archive de diagnostic sans mot de passe ni signature |
| `paths.py`, `logging_setup.py` | emplacements portables et journalisation avec rotation |
| `release_channel.py` | classification d'un tag (`stable` ou `beta`) utilisee par la release |

## Flux principal d'un cycle

```
run_loop() [watcher.py]
  |
  |-- chargement config + signature
  |-- demarrage tableau de bord + icone (sauf --once)
  |-- verification de la politique de mise a jour (si activee)
  |     REQUIRED au-dessus de la version locale -> mode bloque, run --once code 3
  |     sinon -> annoncer la migration eventuelle et poursuivre
  |     puis -> ouvrir le resume des nouveautés si une release stable importante change
  |-- messages diffuses : premier contact memorise sans notifier
  |     puis verification en tache de fond toutes les 5 min, meme en pause
  |     notification des identifiants jamais vus
  |
  |-- planning : hors plage ou creneau deja signe ?
  |     oui -> attendre la prochaine ouverture (tranches de 5 s)
  |
  |-- session = HttpCesarSession ou CesarSession [transport]
  |     HTTP -> login curl_cffi, cookie persistant, aucun Chromium
  |     navigateur -> CesarSession.open(headless=...)
  |
  v
boucle toutes les poll_interval secondes
  |
  |-- planning : fin de plage ou creneau deja signe ?
  |     oui -> fermer la session, attendre, rouvrir
  |
  |-- session.check()  -> AttendanceSignal | None
  |     HTTP -> GET du tableau de bord, parsing des attributs calendrier
  |     navigateur -> rechargement et recherche du bouton
  |     erreur HTTP -> notification et repli navigateur
  |     identifiant stable de l'emargement
  |
  |-- aucun signal -> attendre le cycle suivant
  |
  |-- signal deja traite (state.seen) -> ignorer
  |
  |-- handle_signal() : dry-run, auto, ou confirmation utilisateur
  |     PRESENT -> sign_with_visibility()
  |     ABSENT  -> marquer comme traite
  |     SANS REPONSE -> reessayer apres prompt_retry
  |
  |-- sign_with_visibility() : session.sign(points)
  |     - HTTP -> ouvrir Chrome et injecter PHPSESSID
  |     - eventuellement bascule en navigateur visible
  |     - trace, validation, lecture de la confirmation
  |     - overlay visuel non interactif retire avant validation
  |     - HTTP -> refermer Chrome apres la signature
  |
  |-- succes -> state.mark(), compteurs, notification
  |-- erreur Cesar -> compteur d'erreurs, nouvelle tentative plus tard
  |     (3 erreurs consecutives -> session.restart())
  v
attendre poll_interval puis recommencer
```

En mode HTTP, la detection lit les attributs JSON du calendrier dans la reponse
CESAR. La signature reste toujours rejouee dans Chrome avec la meme session :
le cookie `PHPSESSID` est injecte dans le contexte Playwright juste avant la
signature. Le transport `browser` reste disponible et sert de repli automatique
si le HTTP echoue, est bloque ou renvoie une page inattendue. Ce chemin demande
une réponse fraîche à chaque navigation, bloque les images, polices, médias et
domaines d'analytics, tout en conservant CSS et scripts. Des arguments Chromium
suppriment aussi le GPU, l'audio et les tâches réseau d'arrière-plan.

Au demarrage, `remote_selectors.py` charge un fichier JSON HTTPS heberge dans le
depot. Seules des listes de selecteurs non vides sont acceptees, sans URL ni
JavaScript. Le fichier valide est mis en cache ; en cas de panne reseau, CheckMate
utilise ce cache puis les selecteurs locaux. Les valeurs distantes passent avant
les valeurs locales pour permettre une reprise d'urgence. La variable
`CHECKMATE_REMOTE_SELECTORS=0` desactive ce mecanisme.

## Etat et deduplication

`state.py` conserve un fichier JSON dans le dossier de donnees :

- les cles d'emargements deja traites, avec TTL (`dedupe_ttl`) ;
- les creneaux deja signes, pour ne pas relancer la surveillance avant le
  suivant, meme apres un redemarrage ;
- des compteurs et dates pour le tableau de bord.

Un emargement sans reponse n'est pas marque : il revient apres `prompt_retry`.
Repondre "Absent" marque le creneau comme termine avec le motif `absent` :
la surveillance reprend au creneau suivant, meme apres un redemarrage.

## Tableau de bord et onboarding

Les deux interfaces sont des pages HTML servies localement par
`ThreadingHTTPServer`, avec un jeton aleatoire et une ecoute limitee a
`127.0.0.1`. `window.py` les affiche dans une fenetre pywebview, ou dans le
navigateur si le moteur natif manque.

- `status_server.py` expose l'etat courant et les actions (test de notification,
  verification et installation d'une mise a jour, reconfiguration, logs, arret).
  Le port et le jeton sont publies dans `runtime.json` pour que `ui/` et la CLI
  puissent s'y connecter.
- `setup_server.py` garde l'onboarding web des paquets 0.x sans binaire natif.
  Depuis T6, `checkmate-ui --setup` porte le meme parcours en Rust
  (`native_setup.rs`) : test de connexion, identifiants, signature, planning,
  notification et demarrage automatique, sans `setup-runtime.json`.

## Mises a jour

`updates.py` interroge les releases GitHub et filtre les candidates selon
`updates.channel` (`stable` ou `beta`). Le canal explicite de la configuration
reste prioritaire ; sans valeur explicite, il suit la version installee.

Chaque release peut porter deux marqueurs dans son corps, ajoutes en tete par le
workflow de release :

```
CHECKMATE-MIGRATION: 0
CHECKMATE-REQUIRED: 0
```

`0` signifie non applicable. Sinon, la valeur est une raison courte conservee
dans `Release.migration_reason` ou `Release.required_reason`.

`update_policy()` produit un `UpdatePolicy` qui contient :

- `latest` : la version la plus recente du canal courant ;
- `required` : la release `REQUIRED` la plus recente au-dessus de la version
  locale ;
- `migration` : la premiere release `MIGRATION` au-dessus de la version locale ;
- `available` : vrai si `latest` est plus recente que la version locale ;
- `install_target` : `migration` si une etape intermediaire existe, sinon
  `latest` si une mise a jour est disponible.

Au demarrage, `watcher.py` evalue cette politique avant d'ouvrir CESAR. Si
`required` existe, la surveillance ne demarre pas : notification, icone en
attention requise, tableau de bord en mode bloque et code de sortie 3 pour
`run --once`. L'installation et l'arret restent accessibles depuis le tableau de
bord. Une erreur reseau ou une verification desactivee laisse l'application
fonctionner.

`self_update.prepare()` telecharge `install_target`, verifie le SHA256, puis
`self_update.py` delegue l'installation a un processus detache : installeur Inno
sous Windows, script shell sous Linux. Une migration est donc installee avant la
cible finale. Apres redemarrage, elle sort de la fenetre de mise a jour et
l'etape suivante peut etre proposee.

`release_notes.py` compare la version precedente a la version courante. Seule une
release stable majeure ou mineure, ou le passage d'une beta a sa version stable,
avec un resume present dans le fichier JSON embarque ouvre la fenetre des
nouveautes. La version lancee et la version fermee sont conservees dans `state.py`.
Le tableau de bord recoit le resume dans `/api/status`, puis l'action
`dismiss-release` memorise sa fermeture. Le popup est rendu dans `status_ui.py`
avec focus piege, touche Echap et mouvement reduit.

Le champ `teaser` du meme fichier fournit un micro-resume court. Le workflow de
release l'ajoute aux notes GitHub avec le marqueur `CHECKMATE-SUMMARY`. Les
versions deja installees lisent donc ce marqueur via l'API GitHub et peuvent
afficher la raison de mettre a jour avant l'installation, sans attendre d'embarquer
le nouveau resume complet.

Cote publication, `.github/release-markers.txt` porte les deux valeurs de la
prochaine release. Le workflow refuse un marqueur absent ou vide. Un marqueur
non nul passe par l'environnement GitHub `release-manual`, qui exige une
approbation humaine. Les valeurs `0`/`0` passent par `release-auto`. La
configuration exacte des environnements est documentee dans
[`CONTRIBUTING.md`](../../CONTRIBUTING.md#environnements-github-de-publication).

## Moteur de surveillance (T4)

Depuis T4, la boucle vit dans Rust :

| Crate | Role |
|---|---|
| `checkmate-core` | planning, detection du calendrier, notes, cle de signal, etat, decisions de boucle |
| `checkmate-platform` | session HTTP CESAR, cookies, veille des notes, boucle, helper de signature, migration, API locale |
| `checkmate-cli` | commandes clap et codes de sortie |

La session HTTP suit les redirections a la main pour voir chaque `Set-Cookie`,
comme `curl_cffi`. Les cookies restent dans `http-cookies.json`, en `600`.

`checkmate run` :

- charge la configuration et fusionne les selecteurs distants ;
- sauvegarde puis marque une installation `0.7.x` migree ;
- bloque sur `CHECKMATE-REQUIRED` avec le code 3 en `--once`, et en continu avec
  l'etat `blocked` dans l'API locale ;
- suspend la surveillance hors plage, sur creneau signe ou absent ;
- publie l'instantane avant de suspendre, pour que `/api/status` ne renvoie
  jamais `null` pendant l'attente ;
- detecte, deduplique, demande confirmation ou signe par le helper Python ;
- verifie les notes CESAR (`/mes-notes`) a l'intervalle de `[grades]`, hors plage
  et pendant l'attente du prochain creneau ;
- compare les lignes de notes a l'instantane `grades` de `state.json`, notifie les
  nouvelles et conserve les cles deja vues, y compris celles publiees pendant que
  l'ordinateur etait eteint ;
- lit les tableaux de notes ou, si CESAR rend des cartes UV/matiere sans tableau,
  les blocs `Moyenne :` des accordeons ; la moyenne du groupe est ignoree ;
- initialise l'instantane sans notification au premier lancement, sauf si
  `grades.notify_existing` est vrai ;
- conserve les notes detectees dans `grades.history` et les expose dans
  `/api/status` pour la carte « Dernieres notes » du tableau de bord ;
- redemarre la session apres trois erreurs consecutives et s'arrete proprement
  sur SIGTERM et SIGINT ;
- demarre `checkmate-ui --tray` apres l'API locale, le relance s'il s'arrete et
  l'arrete avec la boucle.

L'API locale sert `GET /api/status` et `POST /api/action` avec
`X-CheckMate-Token`, sur `127.0.0.1` uniquement. Toutes les actions du tableau
de bord sont couvertes : `quit`, `configure`, `test-notification`,
`check-update`, `install-update`, `dismiss-release`, `open-logs` et
`set-channel`. `runtime.json` garde le format
Python. Le service est retire en T6.

## Migration Rust

La reecriture 1.0 est suivie par tranches dans l'epic
[#144](https://github.com/MattiaPARRINELLO/autologin/issues/144). La repartition
des responsabilites entre Python et Rust, ressource par ressource et tranche par
tranche, est fixee dans [migration-rust.md](migration-rust.md).

## Frontiere de securite

- Le mot de passe ne passe jamais dans les logs ; il vient du trousseau ou de
  `CHECKMATE_PASSWORD`.
- Le fichier `http-cookies.json` contient la session CESAR, est limite aux
  permissions `600` et n'est jamais affiche dans les logs ou les notifications.
- Les serveurs locaux n'ecoutent que sur `127.0.0.1` et exigent un jeton.
- La signature est stockee en points, pas en image.
- Aucun secret n'est ecrit dans la configuration par defaut.

## Interface native GPUI

La coquille Rust de la tranche T1 lit l'API locale Python. Depuis T3, elle
possede aussi la configuration, l'etat, les journaux, le trousseau et les mises
a jour ; Python les relit au demarrage.

### Version epinglee

`gpui` est declare dans `rust/Cargo.toml` avec une version exacte,
`=0.2.2`, et jamais une branche ni `main`. Les features dependent de la cible :

| Cible | Features | Raison |
|---|---|---|
| Linux, FreeBSD | `font-kit`, `x11`, `wayland` | les deux serveurs d'affichage |
| Windows | `font-kit`, `windows-manifest` | manifeste DPI et execution |
| macOS | `font-kit` | backend natif |

`libc` est verrouille a `0.2.189` et `mio` a `1.2.4` dans
`rust/Cargo.lock`. La raison est une incompatibilite transitive :
`gpui 0.2.2` tire `xattr 0.2.3`, qui utilise `libc::ENOATTR`, retire des
definitions Linux dans `libc 0.2.190` ; et `mio 1.2.5` exige justement
`libc >= 0.2.190`. Les deux verrous disparaitront avec une version de GPUI
qui ne depend plus de cette combinaison.

### Procedure de montee

1. Changer la version dans `rust/Cargo.toml`, jamais la source git.
2. `cargo update -p gpui` puis verifier `cargo tree -p checkmate-ui`.
3. `cargo test` : les tests `gpui::test` couvrent le tableau de bord, les cinq
   etapes de l'assistant et les fenetres modales.
4. Comparer les captures textuelles de `rust/crates/checkmate-ui/tests/` avec
   le rendu courant. Une difference inattendue est un echec, pas une mise a
   jour automatique.
5. Verifier la matrice : Linux X11, Linux Wayland, Windows, puis macOS
   manuellement. La CI couvre Linux et Windows, macOS reste manuel jusqu'a la
   tranche T7.
6. Verifier le mode sans fenetre : `CHECKMATE_HEADLESS=1 cargo run -p
   checkmate-cli --bin checkmate-ui` ne doit creer aucune fenetre ni paniquer.
7. Consigner la version et les ecarts dans cette section.

### Lancement

`window.open_url` et `checkmate status` essaient d'abord la coquille native
(`native_ui.open_dashboard`). L'assistant lance `checkmate-ui --setup` : la
fenetre lit et ecrit elle-meme `config.toml` et la signature, sans serveur
intermediaire ni `setup-runtime.json`. La recherche du binaire suit cet ordre :
`CHECKMATE_UI_BINARY`, dossier de l'executable Python, dossier de l'application
installee, `rust/target/release` puis `debug`, et enfin `PATH`.

### Empaquetage

Les releases 1.0 publient deux binaires Rust : `checkmate`, qui porte le moteur,
et `checkmate-ui`, qui porte la fenetre, l'icone et les integrations systeme.

- Linux : `packaging/build-linux.sh` produit
  `CheckMate-linux-<version>.tar.gz` avec les deux binaires, `LICENSE`,
  `README.md`, `config.example.toml`, la documentation et un `install.sh` qui
  copie les binaires dans `~/.local/bin` et active l'unite systemd utilisateur.
  Aucun fichier Python n'est embarque et l'archive est refusee si un `.py` y
  apparait.
- Windows : `packaging/build-windows.ps1` compile les deux binaires, les
  rassemble avec l'icone, la licence et le README, puis appelle Inno Setup.
  `packaging/checkmate.iss` installe les raccourcis et l'autostart, et
  `packaging/verify-installer.ps1` verifie l'installation puis la desinstallation
  silencieuse en CI.

L'application Python reste maintenue dans `watcher/` pendant la transition, mais
elle n'est plus livree par les installeurs. L'assistant de configuration GPUI
est natif depuis T6 : il ne depend ni de `setup_server.py` ni d'un interpreteur
Python, et l'ancien service web ne sert plus que de repli aux paquets 0.x.

Les tailles d'artefacts et le démarrage comparés sont publiés dans
[`mesures-1.0.md`](mesures-1.0.md).

### Accessibilite

GPUI 0.2.2 n'expose aucune API d'accessibilite : pas de role, pas de libelle
de lecteur d'ecran. La coquille fournit donc une navigation clavier complete,
un ordre de tabulation explicite, des raccourcis, la fermeture par Echap et des
libelles internes verifiables par test. L'exposition aux lecteurs d'ecran est
bloquee en amont et suivie dans
[#163](https://github.com/MattiaPARRINELLO/autologin/issues/163).

### Mode sans fenetre

`checkmate-ui --headless` ou `CHECKMATE_HEADLESS=1` ne cree aucune fenetre : le
binaire lit `runtime.json`, affiche un resume et sort. `--check` ajoute un code
de sortie non nul si le service local est absent. Sans ces drapeaux, la fenetre
est creee a la demande, detruite a la fermeture, et le processus rend le GPU en
sortant ; le moteur Python continue de tourner, donc une nouvelle ouverture ne
redemarre rien.

GPUI 0.2.2 n'expose pas d'icone de fenetre. L'icone partagee reste
`watcher/assets/checkmate.png`, referencee par l'installeur, et son integration
systeme est livree en T2 avec l'icone de barre d'etat.

### Integrations systeme (T2)

L'icone, les notifications et le demarrage automatique vivent dans
`checkmate-platform`, jamais dans la boucle GPUI.

| Besoin | Linux | Windows |
|---|---|---|
| Icone | `ksni` (StatusNotifierItem) | `tray-icon` avec une boucle `winit` |
| Notifications | `notify-rust` sur D-Bus | `notify-rust` sur WinRT |
| Autostart | unite systemd utilisateur | valeur `Run` du registre |

`checkmate-ui --tray` est un processus separe, lance par le moteur. Il interroge
`/api/status` toutes les dix secondes et met a jour l'icone sans recreer l'item.
Ses clics ouvrent le tableau de bord dans un nouveau processus ou appellent
`/api/action`. Une reponse illisible ou un jeton refuse laisse l'icone en place :
seul un service injoignable pendant six cycles l'arrete. Le moteur la relance
ensuite si elle disparait.

Les notifications passent par `checkmate-ui notify`, appele par le moteur Python
et par l'assistant. Le titre, le corps et l'urgence sont identiques a
`notifications.py`. Sous Linux, l'identifiant de remplacement est deduit du
titre, donc deux alertes successives ne s'empilent pas. Si le service manque,
une fenetre de confirmation s'affiche, l'absence est ecrite dans
`checkmate-native.log` et aucune nouvelle tentative n'est faite en boucle.

L'autostart passe par `checkmate-ui autostart enable|disable|status|restart`.
Python fournit le chemin du binaire et de `config.toml` ; Rust ecrit l'unite ou
l'entree de registre et l'active. L'ancienne tache planifiee Windows est retiree
au passage.

### Instance unique et arret propre

`checkmate-platform` reserve une plage de ports derivee du dossier de donnees.
Le port lie est le verrou : un second `checkmate-ui` le detecte, demande le
premier plan a la fenetre existante et sort sans creer de seconde fenetre. Le
verrou disparait avec le processus, donc aucun fichier perime apres un plantage.

Le moteur de surveillance utilise une plage distincte. Un second `checkmate run`
constate l'instance vivante, ouvre le tableau de bord et rend la main. Sans cette
separation, le moteur occupait le verrou de l'interface et `checkmate-ui`
sortait sans afficher de fenetre.

SIGTERM et SIGINT demandent l'arret : la tache en cours est annulee, Playwright
ferme Chromium, `runtime.json` est retire, l'icone native est arretee et l'etat
est deja ecrit sur disque a chaque mutation. Un kill pendant une signature ne
laisse donc ni navigateur ni icone orphelins.

Si le binaire `checkmate-ui` manque, Python reprend l'icone `pystray`, les
notifications et l'autostart historiques. Ce repli protege d'un paquet
incomplet ; aucun drapeau ne permet de revenir en arriere une fois T2 livree.

### Services applicatifs (T3)

La CLI `checkmate` porte les services annexes. Les regles pures vivent dans
`checkmate-core` (`config`, `schedule`, `state`, `updates`, `policy`,
`release_notes`, `analytics`, `broadcast`, `remote_selectors`, `support`) et les
entrees/sorties dans `checkmate-platform`. La boucle et la signature restent
Python jusqu'en T4.

| Service | Module Rust | Fichier partage |
|---|---|---|
| Configuration | `config`, `config_io` | `config.toml` |
| Etat | `state`, `state_io` | `state.json` |
| Journal | `logging` | `checkmate-watcher.log` |
| Trousseau | `credentials` | Secret Service, Credential Manager, repli 0600 |
| Mises a jour | `updates`, `policy`, `releases_io`, `update_io` | cache de releases, `updates/` |
| Notes | `release_notes`, `release_notes_io` | `state.json` |
| Analytics | `analytics`, `analytics_io` | `install-id` |
| Diffusion | `broadcast`, `broadcast_io` | `state.json` |
| Selecteurs | `remote_selectors`, `selectors_io` | `selectors-cache.json` |
| Support | `support`, `support_io` | `support/checkmate-support-*.zip` |

Le verrou de configuration est un fichier `config.lock` voisin. Les ecritures
passent par un temporaire en 0600 puis un remplacement avec quatre tentatives,
comme Python. La journalisation tourne a 2 Mo avec cinq archives. Le client
GitHub garde un cache de cinq minutes et traite un rate limit comme une panne :
il ne bloque jamais le demarrage. `run --once` rend le code 3 quand
`CHECKMATE-REQUIRED` exige une version plus recente.

Pendant T3, une modification faite par Rust n'est vue par Python qu'au
redemarrage suivant. Cette limite temporaire est documentee dans le guide
utilisateur et disparait avec la boucle Rust en T4.

### Navigateur de signature (T5)

La signature CESAR passe par le crate `checkmate-browser`, client CDP
`chromiumoxide`. Playwright et Python ne sont plus appeles par le moteur Rust.

- **Source** : Chrome for Testing, version epinglee `158.0.8127.88` dans
  `download.rs`. L'archive et l'empreinte SHA-256 de chaque plateforme sont
  figees dans le binaire ; aucune URL n'est resolue a l'execution. Une montee de
  version est un commit dedie qui remplace la version et les cinq empreintes
  (`linux64`, `linux-arm64`, `win64`, `mac-arm64`, `mac-x64`).
- **Emplacement** : `donnees/checkmate-watcher/chromium/<version>/`, sous le
  dossier de donnees de l'application. Le profil du navigateur reste
  `donnees/checkmate-watcher/profile/`, deja utilise par Python.
- **Espace disque** : l'archive pese environ 200 Mo et l'extraction autant. Le
  telechargement exige l'espace restant plus 128 Mo de marge, verifie avant
  l'ecriture. L'archive est supprimee apres extraction ; un echec de
  verification supprime l'archive corrompue.
- **Reprise** : l'archive partielle est conservee dans
  `chromium/<version>/<archive>.part` et reprise par une requete `Range`. Une
  coupure reseau n'invalide pas le travail deja fait. Une empreinte incorrecte
  efface le fichier et demande un nouveau telechargement.
- **Mise a jour** : une nouvelle version epinglee cree un nouveau dossier ; le
  moteur ne supprime pas l'ancien pendant la mise a jour. Le nettoyage des
  anciennes versions appartient a T6.
- **Message d'echec** : l'erreur indique la version, la cause, le dossier a
  liberer et l'option `[watcher] executable_path` pour imposer un binaire local.
- **Plateforme non epinglee** : le binaire refuse explicitement de telecharger
  et renvoie vers `executable_path` au lieu de choisir un navigateur systeme.
  La matrice des versions supportees est dans
  [`compatibilite-navigateurs.md`](compatibilite-navigateurs.md).
- **Lancement** : memes arguments que `browser.py` et `cesar.py`
  (`--no-first-run`, `--no-default-browser-check`, `--disable-gpu`,
  `--disable-dev-shm-usage`, `--mute-audio`, `--disable-background-networking`,
  `--disable-features=Translate,BackForwardCache`), fenetre 1366x900 et profil
  `config.watcher.profile_dir`. Le mode visible n'est utilise que si la
  configuration le demande.
- **Fermeture** : `BrowserSession::close` demande la fermeture CDP, attend le
  processus puis annule la tache de lecture des evenements. Le processus enfant
  est aussi tue par `chromiumoxide` si la session est abandonnee.
- **Navigation** : `session::navigate` charge l'URL avec un delai de 45 s puis
  attend `document.readyState != loading`, equivalent de `domcontentloaded`.
  Les selecteurs restent ceux de la configuration, cache distant inclus, et
  `wait_visible` les sonde toutes les 200 ms avec un message qui les liste.
- **Session** : apres la detection HTTP, le moteur transmet la valeur de
  `PHPSESSID` a `session::set_session_cookie`, qui la pose avant la navigation.
  La valeur ne passe jamais par un journal ni par un message d'erreur. Sans
  cookie, le navigateur suit le formulaire de connexion comme Playwright.
- **Trace** : `trace::draw_dom` rejoue chaque point en `mousedown`/`mousemove`/
  `mouseup` et `pointerdown`/`pointermove`/`pointerup`, avec des `offsetX/Y` et
  `pageX/Y` explicites, comme `EVENT_DRAW_JS`. L'encre est mesuree avant et
  apres ; un trace reduit a un point ou a une ligne est refuse. Si la librairie
  du site ignore les evenements DOM, `draw_mouse` rejoue le trace par
  `Input.dispatchMouseEvent`, apres avoir attendu que le canvas soit decouvert.
  La mise a l'echelle de `signature.json` vit dans `checkmate-core::signature`.
- **Overlay** : `overlay::show` pose un decor `pointer-events: none` decoupe
  autour du canvas, donc aucun clic n'est intercepte. `overlay::progress` suit
  le trace et `overlay::remove` retire le noeud et son style avant le clic de
  confirmation.
- **Confirmation** : `confirm::is_success` reconnait les mots de succes accents
  compris. Un texte different mais sans mot de succes est un echec. Le bouton
  d'emargement doit disparaitre, sinon la page est rechargee une fois pour
  verifier qu'il a bien ete retire.
- **Reprise** : un navigateur ferme avant le clic de confirmation declenche une
  seule nouvelle tentative. Apres le clic, l'etat est inconnu : aucune seconde
  signature n'est envoyee, la detection HTTP du cycle suivant tranche et la cle
  de deduplication empeche un doublon.
- **Diagnostics** : `diagnostics::Diagnostics` ecrit
  `diagnostics/signature-AAAAMMJJ-HHMMSS-micro/` avec `diagnostic.json`,
  `canvas.png` et `page.png`, comme Python. Le JSON ne contient ni cookie, ni
  mot de passe, ni valeur du champ cache (seulement sa longueur), ni les points
  bruts. La capture de page masque les canvas avant la prise de vue. Chaque
  fichier est plafonne a 2 Mo, une tentative a 5 Mo et seules les cinq dernieres
  sont conservees.
