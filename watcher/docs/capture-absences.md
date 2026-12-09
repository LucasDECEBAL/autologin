# Capturer la page d'absences CESAR

La veille du soir a besoin de la vraie structure de la page CESAR qui expose les
présences et absences. Cette capture est réservée aux mainteneurs : elle demande
un compte CESAR et peut contenir des données personnelles.

## Capture

Depuis le dossier `rust/`, avec un binaire construit :

```bash
checkmate veille capture --output captures/absences
```

La commande ouvre un Chromium visible. Connecte-toi à CESAR, ouvre la page
« Mes Absences » (`/mes-absences`), puis reviens au terminal et appuie sur
Entrée. Le lecteur comprend le tableau réel et ignore les absences justifiées.

Deux fichiers sont écrits dans le dossier de sortie :

| Fichier | Contenu |
|---------|---------|
| `absences.html` | HTML de la page au moment de la capture |
| `capture.json` | URL, instant et marqueur utilisé |

`captures/` est ignoré par git. Ne commite jamais une capture brute : elle peut
montrer les présences d'autres élèves. Si tu dois partager un extrait, masque les
données personnelles.

## Vérifier la lecture

```bash
checkmate veille inspect --html captures/absences/absences.html --date 2026-12-09
```

La commande affiche les cours lus avec le marqueur configuré dans
`[veille] absences_marker`. Si elle répond "marqueur absent", la page réelle ne
suit pas encore le format de l'émulateur : garde le HTML hors du dépôt et
transmets-le pour adapter le lecteur et le marqueur.

## Référence émulateur

L'émulateur expose une page de référence avec le marqueur
`data-checkmate-absences-value` :

```bash
python3 emulator/server.py --port 8787 --scenario emulator/scenarios/cesar-simplifie
```

La page `/absences` et les boutons `normal`, `alert` et `absent` de `/admin`
permettent de tester la lecture et la détection sans compte CESAR. Les détails
sont dans [`emulator/README.md`](../../emulator/README.md).
