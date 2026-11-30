# Test de signature sur un compte CESAR reel

Procedure de validation de la signature CDP Rust sur le vrai CESAR, pour
l'issue [#217](https://github.com/MattiaPARRINELLO/autologin/issues/217).

A faire dans un creneau sans enjeu, avec un emargement reellement ouvert. Le
test envoie une vraie signature : elle ne peut pas etre annulee depuis
CheckMate.

## Preparation

1. Construire le binaire Rust :

   ```bash
   cd rust
   cargo build --release -p checkmate-cli --bin checkmate
   ```

2. Verifier que la signature enregistree est utilisable et que le compte est
   configure dans le trousseau :

   ```bash
   cd watcher
   uv run python -m checkmate_watcher.real_test \
     --config ~/.config/checkmate-watcher/config.toml
   ```

   Le script affiche la configuration de test, les chemins et la commande,
   sans envoyer de signature. Il refuse de continuer si le binaire, la
   configuration ou la signature manquent.

3. Relire l'affichage. La configuration de test doit indiquer :

   - navigateur visible ;
   - confirmation obligatoire ;
   - etat isole dans un dossier temporaire ;
   - mises a jour et statistiques desactivees ;
   - planning, profil navigateur, cookies et identifiants inchanges.

## Lancement

Au moment ou un emargement est ouvert dans CESAR :

```bash
cd watcher
uv run python -m checkmate_watcher.real_test \
  --config ~/.config/checkmate-watcher/config.toml \
  --yes
```

Le script lance d'abord `checkmate self-test`, qui verifie la configuration, la
signature, le moteur CDP et la session HTTP. Il lance ensuite
`checkmate run --once`, qui detecte l'emargement, ouvre le navigateur visible et
demande la confirmation.

Pour imposer un binaire :

```bash
CHECKMATE_BIN=~/Documents/dev/perso/autologin/rust/target/release/checkmate \
  uv run python -m checkmate_watcher.real_test --config ... --yes
```

## Pendant le test

| Observation | Attendu |
|---|---|
| Detection | Le journal annonce un bouton d'emargement, sans erreur de session |
| Navigateur | Chrome for Testing s'ouvre en visible, sans redemander le mot de passe |
| Popup | Le canvas CESAR est decouvert, puis le trace est rejoue |
| Overlay | Le decor CheckMate ne bloque aucun clic et disparait avant validation |
| Confirmation | Le texte du site est lu et contient un mot de succes |
| Fin | Le bouton d'emargement disparait, le navigateur se ferme |
| CESAR | La presence est enregistree une seule fois |

Noter le texte exact de la confirmation, la duree approximative et toute
difference visuelle.

## Apres le test

1. Verifier dans CESAR que la presence est enregistree une seule fois.
2. Verifier qu'aucun processus ne reste :

   ```bash
   pgrep -af "chrome|chromium"
   ```

3. Ouvrir le dernier dossier de diagnostic affiche par le script :
   `diagnostics/signature-*`. Verifier `diagnostic.json` :
   - `covered` vaut `false` au moment du trace ;
   - les compteurs d'evenements augmentent ;
   - l'encre mesuree n'est ni un point ni une ligne ;
   - aucun cookie, mot de passe ni valeur du champ cache n'apparait.
4. Lire la fin du journal `checkmate-watcher.log`.
5. Joindre a #217 : version de CheckMate, version de Chrome, resultat, texte de
   confirmation, extrait de journal sans secret et resume du diagnostic. Ne pas
   joindre le dossier `diagnostics/` complet : il contient une capture de page.

## Echecs courants

| Message | Cause probable | Action |
|---|---|---|
| `element introuvable ...` | selecteur CESAR change ou page inattendue | recuperer l'URL et les selecteurs, ouvrir un correctif de selecteurs |
| `canvas de signature sans dimensions` | popup non ouverte ou animee trop longtemps | verifier le clic sur le bouton, rejouer avec `--verbose` |
| `la signature n'a pas ete prise` | canvas anime ou librairie qui ignore les evenements | comparer avec le diagnostic, verifier le repli souris |
| `aucune confirmation affichee` | bouton de validation different ou lenteur | verifier `signature_save` et le texte du site |
| `confirmation inattendue du site` | message metier non reconnu | ajouter le mot de succes et un test |
| `bouton d'emargement toujours visible` | enregistrement refuse ou page non rafraichie | verifier CESAR avant toute nouvelle tentative |
| `navigateur ferme pendant la signature` | fenetre fermee par l'utilisateur | relancer une fois, verifier l'absence de doublon |
| `est trop ancien` | navigateur impose sous Chromium 120 | mettre a jour ou retirer `executable_path` |
| telechargement impossible | reseau ou espace disque | liberer de l'espace, relancer, verifier la reprise |

## Nettoyage

Le script supprime la configuration temporaire si elle contient un mot de passe
en clair. Sinon elle reste pour un second essai. Le dossier de test peut etre
supprime apres avoir joint les elements a #217 :

```bash
rm -rf /tmp/checkmate-test-reel-*
```

Le profil navigateur et les cookies HTTP reels ne sont pas modifies par le
script, sauf si le test les utilise. Aucun fichier de configuration de
l'application n'est reecrit.
