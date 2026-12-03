# Frontiere Python et Rust pendant la migration 1.0

Ce document fixe qui possede chaque ressource pendant la reecriture. Il complete
l'epic [#144](https://github.com/MattiaPARRINELLO/autologin/issues/144) et la
tranche T0.

## Regles

1. **Un seul ecrivain par ressource.** Un fichier mutable a exactement un
   proprietaire a un instant donne. Les autres processus le lisent seulement.
2. **Python reste la reference** jusqu'a la tranche qui transfere la ressource.
   Rust ne prend jamais une ressource par effet de bord.
3. **Une bascule est un commit dedie**, avec un test de migration et un retour
   arriere possible tant que la ressource est partagee.
4. **La compatibilite des fichiers est obligatoire** jusqu'a la tranche T6.
   La suppression d'un ancien format passe par le marqueur
   `CHECKMATE-MIGRATION`.
5. **Aucune double ecriture.** Si les deux implementations doivent lire un
   fichier, une seule ecrit, l'autre le fait via l'API locale.
6. **La coquille Rust n'execute pas la boucle** avant la tranche T4.

## Proprietaire par tranche

`L` signifie lecture seule, `E` ecriture.

| Ressource | T0 | T1 GPUI | T2 OS | T3 services | T4 moteur | T5 signature | T6 1.0 |
|---|---|---|---|---|---|---|---|
| `config.toml` | Python E | Python E | Python E | Rust E | Rust E | Rust E | Rust E |
| `state.json` | Python E | Python E | Python E | Python E | Rust E | Rust E | Rust E |
| `runtime.json`, `setup-runtime.json` et API locale | Python E | Python E, Rust L | Python E, Rust L | transition | Rust E | Rust E | supprime |
| Logs | Python E | Python E | Python E, Rust E | Rust E | Rust E | Rust E | Rust E |
| Trousseau | Python E | Python E | Python E | Rust E | Rust E | Rust E | Rust E |
| Signature et session CESAR | Python E | Python E | Python E | Python E | Python E | Rust E | Rust E |
| Mises a jour et notes | Python E | Python E | Python E | Rust E | Rust E | Rust E | Rust E |
| Icone et notifications | Python E | Python E | Rust E | Rust E | Rust E | Rust E | Rust E |
| Autostart | Python E | Python E | Rust E | Rust E | Rust E | Rust E | Rust E |
| Interface | HTML | GPUI | GPUI | GPUI | GPUI | GPUI | GPUI |
| Binaire publie | Python | Python | Python | Python | beta Rust | beta Rust | Rust |

## Points de bascule

- **T1** : `runtime.json`, `setup-runtime.json` et l'API locale restent ecrits
  par Python. La coquille Rust lit, affiche et declenche des actions. Aucune
  ecriture de fichier cote Rust. La beta publiee remplace pywebview par GPUI,
  Python reste le moteur. Le binaire `checkmate-ui` est lance par Python quand
  il est present ; s'il manque, Python journalise l'erreur et retombe sur
  pywebview puis le navigateur pour ne pas bloquer l'utilisateur.
- **T2** : l'icone, les notifications et l'autostart passent au Rust. Python
  n'affiche plus d'icone et ne cree plus de service. Le moteur continue et
  demande les notifications au binaire natif. Les journaux du moteur restent
  dans le fichier Python ; les integrations natives ecrivent leur propre
  `checkmate-native.log`. Aucun drapeau de bascule ne survit a la tranche : le
  repli Python ne s'active que si `checkmate-ui` manque ou echoue.
- **T3** : la config, l'etat, les logs, le trousseau, les mises a jour et les
  notes passent au Rust. Rust ecrit `config.toml`, `state.json`, les journaux et
  le cache des selecteurs ; Python les relit au demarrage. La CLI `checkmate`
  expose `config`, `state`, `update`, `run --once`, `notes`, `analytics`,
  `broadcast`, `selectors`, `support-bundle` et `credentials`. La boucle et la
  signature restent Python. Le repli chiffre du trousseau est documente dans le
  guide utilisateur.
- **T4** : la boucle, le planning, la detection HTTP et l'etat passent au Rust.
  Python ne garde que la signature, appelee comme helper par
  `checkmate_watcher.sign_helper`. Rust sert l'API locale et ecrit
  `runtime.json` ; l'API est retiree en T6. Le `run` Python delegue au binaire
  `checkmate` quand il est present, et journalise dans `checkmate-python.log`
  sinon, pour qu'un seul processus ecrive `checkmate-watcher.log`.
- **T5** : la signature passe au CDP Rust. Python ne sert plus a rien dans le
  produit. La compatibilite des fichiers reste jusqu'en T6. Le navigateur est
  Chrome for Testing, epingle et telecharge au premier lancement ; la matrice
  et les versions supportees sont dans
  [`compatibilite-navigateurs.md`](compatibilite-navigateurs.md).
- **T6** : Python disparait de l'installeur. Le marqueur
  `CHECKMATE-MIGRATION` couvre la reprise des fichiers `0.7.x` et la procedure
  de retour arriere vers `0.7.x` est documentee.

## Double publication 0.x et 1.0

Pendant la sortie de la 1.0, les deux familles d'artefacts coexistent sans se
melanger :

- les versions stables `0.x` restent publiees depuis `main` avec les artefacts
  Python, donc le canal stable ne change pas ;
- les versions `1.x` sont publiees en Rust, les betas depuis `beta`, les stables
  depuis `main`.

La famille est deduite du numero majeur du tag : `python` pour `0.x`, `rust` a
partir de `1.0`. Le workflow de release refuse un tag `0.x` sur `beta`, sinon
une release Python existante serait remplacee par des binaires Rust. Les sommes
SHA256, les noms d'artefacts et le marqueur `prerelease` restent communs aux deux
familles, ce qui permet a l'auto-mise a jour de suivre son canal sans collision
de version.

## Etat partage

Pendant T1 et T2, Rust ne modifie ni `config.toml` ni `state.json`. Toute action
qui les change passe par `/api/action`, donc par Python. Un test de contrat sur
l'API locale detecte les divergences.

A partir de T3, Rust devient proprietaire de `config.toml`, `state.json`, des
journaux, du trousseau et des mises a jour. Depuis T4, la boucle Rust est le
seul ecrivain de `state.json` et de `checkmate-watcher.log` :

- la configuration est relue au demarrage de la boucle ; une modification
  pendant l'execution est signalee par `restart_required` puis prise en compte
  au redemarrage suivant ;
- l'etat est relu au debut de chaque cycle, donc une commande
  `checkmate state` est visible sans redemarrer ;
- les selecteurs distants sont telecharges et fusionnes uniquement par Rust,
  avant l'ouverture de la session ;
- le mot de passe vient du trousseau, ou du repli chiffre Rust. La boucle le
  transmet au helper de signature par l'environnement, jamais par la ligne de
  commande, pour que Python n'ait pas a relire le repli.

Le format reste compatible dans les deux sens : un `state.json` ecrit par
Python est relu sans perte par Rust, qui conserve les cles inconnues, et un
`state.json` ecrit par Rust reste lisible par `state.py`, qui conserve aussi
les cles inconnues depuis T4. Les fixtures de parite couvrent la configuration,
le planning, la connexion, la detection, l'etat, les selecteurs, la diffusion,
les notes et les mises a jour.

## Transport navigateur de secours (decision T4.8)

La detection CESAR est HTTP. Sur erreur de transport, la boucle Rust notifie
l'utilisateur et reessaie au cycle suivant ; la signature, elle, ouvre toujours
Chrome par le helper Python. Aucun second moteur de detection navigateur n'est
porte en T4 : un transport CDP Rust avec blocage des images, polices, medias et
analytics appartient a T5, qui remplace deja la signature Python. Cette
decision evite deux implementations concurrentes et deux caches de session.

## Retour arriere

Tant que Python est embarque, la beta precedente reste le chemin de retour. A
partir de T6, le retour arriere s'appuie sur les sauvegardes automatiques des
fichiers migres et sur les artefacts `0.7.x` encore publies.

## Risques pour T5 et T6

Risques releves a la sortie de T4, a traiter pendant T5 ou T6.

### Signature et helper Python

Depuis T5, la boucle Rust signe directement par CDP : plus de Playwright, plus
de helper de signature, plus de mot de passe transmis par l'environnement.

- `signature_helper` ne sert plus qu'a localiser un interpreteur pour les
  actions de configuration Python heritees et a trouver le binaire voisin. Il
  n'est plus appele par l'assistant natif.
- Les installeurs 1.0 livrent `checkmate` et `checkmate-ui` sans Python : les
  deux binaires Rust portent le moteur et la coquille. L'archive Linux est
  produite par `packaging/build-linux.sh`, l'installeur Windows par
  `packaging/build-windows.ps1` et `checkmate.iss`. Depuis T6, l'assistant de
  configuration GPUI est natif (`checkmate-ui --setup`, module `native_setup`)
  et ne depend plus de `setup_server.py` ni de `setup-runtime.json`. Le serveur
  web Python reste seulement le repli des paquets 0.x sans binaire natif.
- Le format de `signature.json` est relu par `checkmate-core::signature` et par
  Python. Les diagnostics Rust ont ete valides contre l'emulateur seulement,
  pas contre une capture CESAR recente.
- Le vrai CESAR n'a pas ete sollicite : la validation sur compte reel reste
  ouverte dans T7.

### API locale et coquille

- `runtime.json` et `/api/status`/`/api/action` sont encore servis par Rust. Le
  retrait en T6 exige que GPUI lise l'etat natif, avec un test de contrat avant
  suppression.
- La boucle Rust demarre desormais `checkmate-ui --tray` et l'arrete avec
  elle. L'icone d'attention en mode bloque n'a pas ete verifiee de bout en bout
  sur un bureau reel.
- Aucun port ne doit rester ouvert apres le retrait, y compris en cas d'arret
  brutal ; `runtime.json` perime doit etre ignore par PID.

### Plateformes

- Les chemins Windows ne sont pas exerces en T4 : dialogue `ask`
  (PowerShell), `signal-hook`, remplacement atomique des fichiers et rotation
  des journaux.
- `time::OffsetDateTime::now_local()` retombe en UTC si le fuseau n'est pas
  resolu ; le planning peut alors se decaler sur une machine mal configuree.

### Fichiers et migration

- Une reecriture de `config.toml` perd les commentaires, comme `tomli_w`.
- Les sauvegardes `*.bak-*` de la migration ne sont pas purgees.
- L'expansion `$VAR` des chemins appelle encore `std::env::var` dans
  `checkmate-core` ; le deplacement vers la plateforme reste a faire en T6.

### Parite et couverture

- Le domaine `support` n'a pas de fixture de parite : l'archive ZIP n'a pas de
  format texte partage avec Python.
- Le vrai CESAR n'a pas ete sollicite : login CSRF, etape CVEC, attributs de
  calendrier et parcours de signature viennent de l'emulateur et des fixtures.
- Les tests de bout en bout de l'emulateur restent conditionnes par
  `CHECKMATE_E2E=1` cote Python et `CHECKMATE_CHROMIUM_TEST=1` cote Rust. La CI
  Linux installe la version epinglee et rejoue le parcours complet.

### Codes de sortie

- Tranche (#282) : SIGINT (Ctrl+C) rend 130, comme Python ; SIGTERM (arret
  propre, notamment systemd) rend 0. Les arrets normaux (`--once`, instance
  deja active) rendent 0.
