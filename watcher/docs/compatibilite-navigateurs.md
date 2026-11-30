# Compatibilite des navigateurs de signature

La signature CESAR passe par le protocole CDP. Ce document fixe les versions
supportees, la version testee en CI et le message rendu a l'utilisateur.

## Version epinglee

`checkmate-browser` telecharge Chrome for Testing **158.0.8127.88** au premier
lancement. L'archive et l'empreinte SHA-256 de chaque plateforme sont figees dans
`rust/crates/checkmate-browser/src/download.rs`.

| Plateforme | Archive | Executable |
|---|---|---|
| Linux x86-64 | `chrome-linux64.zip` | `chrome-linux64/chrome` |
| Linux ARM64 | `chrome-linux-arm64.zip` | `chrome-linux-arm64/chrome` |
| Windows x86-64 | `chrome-win64.zip` | `chrome-win64/chrome.exe` |
| macOS ARM64 | `chrome-mac-arm64.zip` | `Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing` |
| macOS x86-64 | `chrome-mac-x64.zip` | `Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing` |

Une montee de version remplace la constante, les cinq empreintes et ce tableau
dans un commit dedie, puis se valide par la CI et un parcours reel.

## Matrice supportee

| Navigateur | Version minimale | Version testee | Automatise |
|---|---|---|---|
| Chrome for Testing | 120 | 158.0.8127.88 | Oui, CI Linux |
| Chromium / Chrome systeme | 120 | 158 sous Linux | Manuel |
| Microsoft Edge (Chromium) | 120 | Non execute en CI | Manuel, via `executable_path` |

Le protocole CDP utilise (`Page.navigate`, `Runtime.callFunctionOn`,
`Input.dispatchMouseEvent`, `Network.setCookie`) est stable depuis Chromium 120.
Une version plus ancienne est refusee explicitement au lancement.

## Version trop ancienne

`launch::check_version` lit le produit rendu par `Browser.getVersion`. Si la
version majeure est inferieure a 120, le moteur ferme le navigateur et rend :

```
Chrome/96.0.4664.110 est trop ancien : CheckMate exige Chromium 120 ou plus
recent. Mettre a jour le navigateur ou retirer [watcher] executable_path.
```

Le numero rendu est celui du navigateur reellement lance, pas celui de la
configuration.

## Imposer un navigateur

Pour Edge, un Chromium systeme ou une version de test :

```toml
[watcher]
executable_path = "/usr/bin/chromium"
```

Le telechargement est alors ignore. Un chemin absent ou une version trop
ancienne produit une erreur claire, sans repli silencieux vers un autre
navigateur.

## Limites connues

- La CI n'execute le parcours complet que sous Linux, avec Chrome for Testing
  telecharge par l'exemple `install_chromium`. Windows et macOS compilent et
  testent le reste, mais pas le lancement reel du navigateur.
- Edge et les Chromium systemes sont documentes mais non executes dans la CI a
  cause de leurs versions mouvantes. Les cas sont a rejouer manuellement avant
  une release stable, puis automatises en T7.
- Le canvas CESAR peut etre anime lors de l'ouverture de la popup. Le trace
  attend une geometrie stable, puis un rejeu au vrai curseur si les evenements
  DOM sont ignores.
