# Validation Windows

Objectif : distinguer ce que la CI prouve et ce qui demande une vraie machine
Windows, c'est-a-dire les toasts, le parcours d'onboarding et la signature sur un
compte reel.

## Ce que la CI prouve

Le workflow `Windows validation` construit les binaires Rust, fabrique
l'installeur Inno puis execute `packaging/verify-installer.ps1` sur le runner. Le
script installe silencieusement l'installeur et verifie :

- [x] la presence de `checkmate.exe`, `checkmate-watcher.exe`,
  `checkmate-ui.exe`, `checkmate.ico`, `LICENSE`, `README.md`,
  `config.example.toml` et du desinstalleur ;
- [x] la disparition d'un ancien dossier `_internal` de PyInstaller depose avant
  l'installation, ce qui simule une mise a jour depuis une `0.7.x` ;
- [x] le raccourci du menu Demarrer ;
- [x] la valeur `CheckMate` dans
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, qui doit lancer
  `checkmate-watcher.exe ... run` sans console ;
- [x] l'execution de `checkmate.exe --version` et de
  `checkmate-watcher.exe --version` depuis le dossier installe ;
- [x] la desinstallation silencieuse : plus de binaires, plus de raccourci, plus
  de valeur `Run` et aucun processus restant ;
- [x] le pointage complet contre l'emulateur avec le binaire natif, le tableau de
  bord et son API locale, la notification native et le trousseau Windows.

La CI ne demarre pas de session graphique interactive : elle ne voit ni le rendu
de la fenetre GPUI, ni le toast affiche a l'ecran, ni le comportement apres une
deconnexion de session.

## Ce qui reste a valider sur une vraie machine

1. Windows 10 ou 11 avec une connexion Internet pour le premier lancement.
2. Installer l'installeur publie, sans droits administrateur.
3. Renseigner la configuration. L'assistant `checkmate-ui --setup` utilise encore
   le service de configuration Python pendant la transition : sur une machine
   sans Python, la configuration se fait pour l'instant en copiant
   `config.example.toml` vers `%LOCALAPPDATA%\checkmate-watcher\config.toml`. Le
   portage natif de l'assistant est suivi dans
   [#211](https://github.com/MattiaPARRINELLO/autologin/issues/211).

Les cases ci-dessous ne portent que sur ce qu'un runner sans session graphique
ne peut pas prouver : interaction visuelle, toast affiche a l'ecran, compte CESAR
reel et comportement apres deconnexion. Elles restent a cocher apres un passage
sur une machine Windows reelle, et ne doivent pas etre cochees depuis la CI.

Parcours a valider :

- [ ] l'installation interactive ne demande pas de droits administrateur
- [ ] une mise a jour depuis une `0.7.x` installee conserve configuration,
      signature et mot de passe, puis relance la version Rust
- [ ] le raccourci du menu Demarrer ouvre le tableau de bord GPUI
- [ ] la fenetre s'affiche sans onglet ni barre d'adresse
- [ ] le test de connexion CESAR reussit avec de vrais identifiants
- [ ] le mot de passe est visible dans le Gestionnaire d'identifiants Windows
- [ ] la signature se dessine correctement a la souris
- [ ] le planning propose bien 09:00-12:00 et 13:30-16:30
- [ ] le bouton "Tester la notification" affiche un toast Windows
- [ ] apres deconnexion puis reconnexion, le moteur demarre sans fenetre
- [ ] les logs existent dans `%LOCALAPPDATA%\checkmate-watcher\Logs`
- [ ] au debut d'un creneau, un emargement ouvert declenche la notification
- [ ] "Je suis present" ouvre le navigateur en visible, signe, puis le referme
- [ ] la confirmation d'emargement est bien prise en compte par CESAR

## Commandes de verification

Depuis le dossier d'installation (`%LOCALAPPDATA%\Programs\CheckMate` par
defaut) :

```powershell
.\checkmate.exe --version
.\checkmate-watcher.exe --version
.\checkmate-ui.exe --version
.\checkmate.exe config path
.\checkmate.exe self-test --notify
.\checkmate-ui.exe --check
```

L'installation 1.0 ne contient aucun fichier Python. `checkmate-ui --setup`
echoue si le service de configuration Python est absent : c'est la limite suivie
dans [#211](https://github.com/MattiaPARRINELLO/autologin/issues/211).

## Script automatique

```powershell
powershell -ExecutionPolicy Bypass -File packaging\verify-installer.ps1 -Installer dist-installer\CheckMate-Setup-<version>.exe
```

## Points d'attention

- SmartScreen affichera un avertissement tant que l'executable n'est pas signe.
- Le toast peut etre masque par "Ne pas deranger" ou le mode concentration.
- Le moteur telecharge Chrome for Testing au premier lancement ; sans reseau, la
  detection HTTP fonctionne mais la signature echoue explicitement.
- La desinstallation conserve les donnees utilisateur
  (`%LOCALAPPDATA%\checkmate-watcher`) : les supprimer manuellement pour une
  remise a zero complete.
- La machine doit etre allumee et la session ouverte pour signer.
