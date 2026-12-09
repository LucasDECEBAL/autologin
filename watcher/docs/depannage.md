# Dépannage

## Premier réflexe

```bash
checkmate self-test --notify
```

Le diagnostic indique ce qui manque : mot de passe, signature, navigateur,
trousseau, démarrage automatique, planning, dossier de données. Ajoute
`--verbose` pour les détails.

## Logs

```bash
# Linux
journalctl --user -u checkmate-watcher -f

# fichier de logs
~/.local/state/checkmate-watcher/log/checkmate-watcher.log
```

Sur Windows, ouvre `%LOCALAPPDATA%\checkmate-watcher\Logs\checkmate-watcher.log`.
Les intégrations natives (icône, notifications) écrivent en plus dans
`checkmate-native.log`, dans le même dossier.
Les lignes utiles contiennent `emargement HTTP detecte`, `bouton d'emargement
detecte`, `transport HTTP indisponible`, `connexion reussie`, `signature` ou
`ERREUR`.

## Aucune notification

1. Lance `checkmate self-test --notify`.
2. Coupe le mode silencieux, "Ne pas déranger" ou "Concentration".
3. Sur Windows, autorise CheckMate dans les notifications système : Paramètres >
   Système > Notifications > CheckMate doit être activé.
4. La notification s'affiche sous le nom "CheckMate".
5. Dans l'assistant, la case "J'ai vérifié que la notification s'affiche"
   doit être cochée pour terminer la configuration.
6. Sur Linux, si le service de notification du bureau est absent, CheckMate
   affiche une fenêtre de confirmation et l'indique dans `checkmate-native.log`.

## L'émargement n'est pas détecté

1. Vérifie l'heure : hors créneau, CheckMate ne fait rien. Le planning
   s'affiche avec `checkmate status`.
2. Vérifie que le créneau du jour n'est pas déjà marqué signé avec
   `checkmate state show`.
3. Lance un contrôle manuel :
   ```bash
   checkmate run --once --dry-run -v
   ```
4. Si la connexion échoue, vérifie le mot de passe dans `checkmate-ui --setup`.
5. Un calendrier absent, un challenge ou une erreur 403/429/5xx est journalisé
   et réessayé au cycle suivant. Si les logs affichent `transport HTTP
   indisponible`, vérifie la connexion et la session CESAR.
6. Si CESAR a changé son interface, les logs affichent `aucun bouton
   d'emargement visible` ou `calendrier CESAR absent`. Les sélecteurs restent
   configurables dans `[selectors]`, mais une mise à jour est souvent
   nécessaire.
7. Après un test, pour oublier les émargements déjà traités, arrête le service,
   supprime `state.json` (`~/.local/share/checkmate-watcher/state.json` sous
   Linux, `%LOCALAPPDATA%\checkmate-watcher\state.json` sous Windows), puis
   redémarre le service.

## La veille du soir ne signale rien

1. Vérifie l'état sans contacter CESAR :
   ```bash
   checkmate veille status
   ```
   Les champs `reference` et `volume` indiquent si l'historique est encore trop
   court. Une référence par cours demande au moins 3 occurrences du même jour et
   du même cours.
2. Lance un contrôle manuel :
   ```bash
   checkmate veille check
   ```
   Une erreur `marqueur d'absences CESAR absent et tableau d'absences
   introuvable` signifie que ni le tableau « Mes Absences » ni le marqueur
   `[veille] absences_marker` n'ont été reconnus. Vérifie `absences_path`,
   refais une capture et compare-la avec `checkmate veille inspect` (voir
   [Capturer la page d'absences](capture-absences.md)).
3. Vérifie que la veille est active et que l'heure est correcte :
   ```bash
   checkmate config show
   ```
   Contrôle `enabled`, `time`, `absences_path` et `absences_marker` dans
   `[veille]`.
4. Si CheckMate était fermé à l'heure du contrôle, le prochain démarrage
   rattrape la veille. Sinon, le contrôle reprend le lendemain à l'heure
   configurée.
5. Aucune notification n'est envoyée pour une journée normale, une absence
   prévue, un cours annulé, un jour férié ou un émargement jamais ouvert.
   Vérifie aussi `[notifications] enabled` et `[veille] notify`.
6. Pour repartir d'une référence vide :
   ```bash
   checkmate veille reset --yes
   ```

## Le service ne tourne pas

**Linux** :

```bash
systemctl --user status checkmate-watcher
systemctl --user restart checkmate-watcher
```

**Windows** :

```powershell
reg query HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v CheckMate
```

L'entrée doit lancer `checkmate-watcher.exe ... run` ; une installation
antérieure peut encore pointer vers `checkmate.exe`, qui ouvrait une console au
démarrage. Si elle existe mais échoue, regarde les logs. Un redémarrage de
session suffit souvent après une mise à jour.

## La fenêtre CheckMate ne s'ouvre pas

Le tableau de bord est une fenêtre native GPUI, sans onglet ni barre d'adresse.
Si rien ne s'ouvre, vérifie d'abord que le moteur tourne :

```bash
checkmate-ui --check
```

`--check` sort en erreur si le service local est absent. `--headless` affiche le
même résumé sans créer de fenêtre. Si le moteur répond, le problème vient de la
session graphique : sous Linux, vérifie `DISPLAY` ou `WAYLAND_DISPLAY`.

## La mise à jour échoue

CheckMate refuse d'installer un paquet dont la somme SHA256 ne correspond pas à
celle publiée. Vérifie la connexion réseau, puis réessaie. En cas d'échec
répété, télécharge l'installeur depuis la page des releases et lance-le à la
main.

Si l'application ne redémarre pas après la mise à jour, relance-la depuis le
menu des applications. Les logs se trouvent dans
`~/.local/state/checkmate-watcher/log/checkmate-watcher.log` sous Linux, et dans
`%LOCALAPPDATA%\checkmate-watcher\logs` sous Windows.

## CheckMate demande une mise à jour obligatoire

Un bandeau rouge « Mise à jour obligatoire » signifie qu'une version minimale a
été publiée pour corriger un problème de sécurité ou de compatibilité. La
surveillance reste arrêtée jusqu'à l'installation. Utilise le bouton du tableau
de bord ou lance :

```bash
checkmate update now --yes
```

Le motif du blocage est affiché dans le bandeau. Si GitHub est injoignable,
CheckMate ne se bloque pas : réessaie quand la connexion revient.

## Une migration intermédiaire est demandée

Un bandeau orange « Migration intermédiaire requise » indique une version à
installer avant la cible finale. Installe la version affichée, laisse CheckMate
redémarrer, puis répète l'opération si une autre étape est proposée. Ne saute
pas ces étapes avec une archive plus récente.

Comme une migration peut être irréversible, sauvegarde tes données avant
l'installation :

- Linux : `~/.config/checkmate-watcher` et `~/.local/share/checkmate-watcher` ;
- Windows : `%LOCALAPPDATA%\checkmate-watcher`.

## L'icône de notification est un carré plein

Sous Linux, CheckMate publie une icône StatusNotifierItem avec un vrai pixmap de
64 pixels. Si Plasma ou la barre des tâches affiche encore un aplat, la session
n'expose peut-être pas D-Bus : vérifie que `DBUS_SESSION_BUS_ADDRESS` est défini
et que le service tourne (`checkmate-ui autostart status`).

## L'icône a disparu de la barre

Le moteur lance l'icône dans un processus `checkmate-ui --tray` et la relance
automatiquement si elle s'arrête. Si l'icône manque quand même, redémarre le
service puis consulte le journal :

```bash
systemctl --user restart checkmate-watcher
journalctl --user -u checkmate-watcher -n 50
```

## Le navigateur est introuvable

Au premier lancement, CheckMate télécharge Chrome for Testing dans son dossier
de données. Sans réseau, la détection HTTP fonctionne mais la signature échoue
explicitement.

Tu peux aussi forcer un exécutable déjà installé dans la configuration :

```toml
[watcher]
executable_path = "/usr/bin/chromium"
```

## La signature est refusée

Relance `checkmate-ui --setup`, refais le tracé, puis vérifie la confirmation
affichée par CESAR. Si le site répond autre chose que "présence prise en
compte", la signature n'a pas été validée.

Si le message parle d'un tracé "réduit à un point", la signature enregistrée ou
rejouée ne contient qu'un clic : redessine-la dans l'assistant (le tracé doit
couvrir la zone) puis relance. CheckMate préfère échouer plutôt que de valider
un émargement avec un point.

## La fenêtre visible ne s'ouvre pas

- vérifie que la session graphique est active ;
- sur Linux, teste `DISPLAY` et `WAYLAND_DISPLAY` ;
- sur Windows, vérifie que Chrome for Testing ou le navigateur forcé démarre
  normalement.

## Support

Crée une archive propre avec :

```bash
checkmate support-bundle
```

Le bundle contient la sortie de diagnostic, la configuration sans mot de passe,
les dernières lignes de logs et `diagnostics/`, les cinq dernières tentatives de
signature :

- `diagnostic.json` : taille du canvas et de la page, densité de pixels,
  élément qui recouvre le canvas, nombre d'événements reçus (dont ceux de
  confiance), encre mesurée, longueur de la valeur enregistrée par le site ;
- `canvas.png` : ce qui a été réellement tracé dans le canvas ;
- `page.png` : la page au moment du tracé.

C'est ce qu'il faut pour reproduire un cas où la signature part de travers.

Envoie aussi la sortie de `self-test`.

Ne partage jamais `~/.config/checkmate-watcher/env`,
`%LOCALAPPDATA%\checkmate-watcher\config.toml` s'il contient `password`,
`http-cookies.json` ni le dossier du profil Chromium.
