# Emulateur CESAR

Faux CESAR Emineo local, autonome et sans dependance, pour tester le watcher
comme si c'etait le vrai site. Il ne fait aucun appel reseau.

## Lancer

```bash
python3 emulator/server.py --port 8787
```

Identifiants par defaut : `demo` / `demo`.

| URL | Role |
|-----|------|
| `/connexion` | formulaire de connexion, cookie de session |
| `/` | tableau de bord, bouton d'emargement affiche seulement si ouvert |
| `/absences`, `/mes-absences` | presences et absences du jour, avec le marqueur de la veille |
| `/admin` | ouvrir, fermer, reinitialiser l'emargement et simuler des absences |
| `/api/state` | etat courant en JSON |
| `/api/absences?date=AAAA-MM-JJ` | cours et absences d'une journee en JSON |
| `POST /api/attendance/open` | ouvre une session d'emargement |
| `POST /api/attendance/close` | ferme l'emargement |
| `POST /api/attendance/reset` | remet tout a zero |
| `POST /api/absences` | remplace les cours d'une journee `{date, lessons}` |
| `POST /api/absences/reset` | retire les journees simulees |
| `POST /api/absences/scenario` | applique `normal`, `alert` ou `absent` |
| `POST /api/signature` | enregistre la signature `{points: [...]}` |

Le bouton est rendu cote serveur : un onglet deja ouvert ne le voit apparaitre
qu'apres un rafraichissement, exactement comme sur le vrai CESAR. C'est ce que
le watcher teste en rechargeant la page a chaque cycle.

## Veille du soir

`/absences` et `/mes-absences` servent la journee demandee avec
`?date=AAAA-MM-JJ` et exposent un marqueur HTML
`data-checkmate-absences-value`. Sa valeur est une liste JSON de cours :

```json
[
  {
    "date": "2026-12-09",
    "start": "10:00",
    "end": "11:00",
    "course": "Anglais",
    "room": "A04",
    "status": "absent"
  }
]
```

Les statuts sont `present`, `absent`, `cancelled` et `not_open`. Le dernier
represente un emargement jamais ouvert : ce n'est pas une absence. Les boutons
de `/admin` appliquent une journee `normal`, `alert` ou `absent`, et
`POST /api/absences` permet aux tests d'ecrire une journee precise.

Le nom du marqueur reste configurable dans `[veille] absences_marker` : il sera
ajuste apres la capture de la vraie page CESAR.

## Servir un scenario capture

Le mode `--scenario` remplace les pages generees par des pages capturees, pour
reproduire le vrai DOM de CESAR sans toucher au site :

```bash
python3 emulator/server.py --port 8787 --scenario emulator/scenarios/cesar-simplifie
```

Un scenario est un dossier autonome :

| Fichier | Role |
|---------|------|
| `scenario.json` | manifeste : route vers page, par etat d'emargement |
| `pages/*.html` | pages capturees, une variante par etat |
| `harness.js` | script injecte avant `</body>` pour rebrancher les interactions |
| `assets/` | CSS, JS, polices, images servis sous `/assets/` |

Le manifeste associe chaque route a un fichier, ou a un fichier par etat :

```json
{
  "name": "cesar-simplifie",
  "pages": {
    "/connexion": "pages/connexion.html",
    "/": {
      "default": "pages/tableau-ferme.html",
      "open": "pages/tableau-ouvert.html",
      "signed": "pages/tableau-signe.html"
    }
  },
  "harness": "harness.js",
  "assets": "assets"
}
```

- `default` est obligatoire, `open` et `signed` sont optionnels : un etat
  absent retombe sur `default`.
- Seules les routes declarees et `/assets/` sont servies depuis le scenario.
  `/admin`, `/api/state` et `POST /api/attendance/*` restent a l'emulateur, donc
  tu peux toujours ouvrir et fermer l'emargement depuis `/admin`.
- Le JavaScript du vrai CESAR ne connait pas `/api/signature` : `harness.js`
  rebranche l'ouverture de la modale, le trace et l'enregistrement. Le jeton
  `__ATTENDANCE_CLOSE_DELAY_MS__` y est remplace par la valeur de
  `--attendance-close-delay-ms`.
- Un manifeste invalide (fichier absent, chemin hors du dossier, etat `default`
  manquant) arrete le serveur avec un message explicite.

`emulator/scenarios/cesar-simplifie` sert de reference : il reprend les
selecteurs par defaut du watcher (`.toastui-calendar-day-view`,
`.buttonPresent`, `canvas[data-written-signature-target]`,
`.swal2-html-container`) dans une structure differente des pages generees.

Pour servir une capture reelle et faire tourner le watcher dessus, y compris
sur Windows, voir [Tester avec une capture CESAR](docs/tester-sans-cesar.md).

## Variantes de comportement

`--variant` (repetable) reproduit des conditions du vrai site, pour les bugs
qui ne sortent qu'en conditions reelles :

| Variante | Effet |
|----------|-------|
| `slow-animation` | la modale s'anime pendant 1,2 s : le canvas bouge encore quand le watcher le mesure |
| `mouse-events-only` | le canvas n'ecoute que `mousedown` / `mousemove` / `mouseup` et ignore les evenements pointer |

```bash
python3 emulator/server.py --port 8787 --variant slow-animation
python3 emulator/server.py --port 8787 --variant mouse-events-only
```

Les variantes ne s'appliquent qu'aux pages generees : un scenario capture
(`--scenario`) sert ses propres pages et son propre `harness.js`.

## Brancher le watcher dessus

```bash
cp emulator/watcher.toml ~/.config/checkmate-watcher/emulator.toml
# signature si tu n'en as pas encore : checkmate-ui --setup
cd rust
cargo run -p checkmate-cli --bin checkmate -- run --config ~/.config/checkmate-watcher/emulator.toml -v
```

Puis ouvre `http://127.0.0.1:8787/admin` et clique sur "Ouvrir l'emargement".
Au cycle suivant, le watcher detecte le bouton, affiche la notification, et si
tu acceptes, ouvre une fenetre visible uniquement pour signer, puis la referme.
L'etat passe a "signe" dans `/admin`.

## Test automatique complet

Le test d'integration lance l'emulateur, ouvre l'emargement, execute le moteur
en mode automatique et verifie que la signature est bien enregistree. Il vit
cote Rust et demande Chromium :

```bash
cd rust
CHECKMATE_CHROMIUM_TEST=1 CHECKMATE_CHROMIUM_PATH="$(cargo run -q -p checkmate-browser --example install_chromium -- target/chromium)" \
  cargo test -p checkmate-browser --test sign_emulator -- --test-threads=1
```

La CI le lance dans le job `Rust`.
