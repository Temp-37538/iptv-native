# Reprise du travail

État au 22 décembre 2026. À lire en entier avant de commencer, puis à tenir à jour.

## Règles

- **L'interface est celle du site**, `Temp-37538/moderniptvplayer` (`apps/web`). On reprend les mesures, couleurs, polices et dispositions de son code, pas une version « dans le style ». Le site se lit seulement : ne rien y changer.
- **Rien n'est fusionné sans l'accord du propriétaire.** On travaille sur une branche, avec une pull request.
- **Ce dépôt est public.** Jamais d'adresse de fournisseur, d'identifiant ni de mot de passe, y compris dans les captures, les tests et les messages d'erreur.
- Les comptes vont dans le coffre de Windows, jamais dans la base ni les journaux.
- Pas de site, de serveur ni de compte : tout est local.
- Compiler avec `--locked`, pas de `cargo update` à l'aveugle : `arrayref` 0.3.10 était compromis, on est en 0.3.9.
- Réponses en français, courtes. Dire ce qui se passe avant un long travail. À une simple question, répondre sans lancer d'action.
- Ne pas toucher aux projets mail et WhatsApp depuis ici.

## Où en est le code

| Branche | Contenu | Pull request |
|---|---|---|
| `feat/moteur` | moteur, outil en ligne de commande, tests vidéo | nº 1, vers `main` |
| `feat/interface` | l'application | nº 2, vers `feat/moteur` |

Aucune n'est fusionnée. Le travail continue sur `feat/interface`.

- `crates/iptv-core` : comptes, catalogue, recherche, favoris, reprise, base SQLite. Ses appels bloquent : toujours depuis un fil de travail (`App::watch`, `App::act`).
- `crates/iptv-player` : la lecture, dans la fenêtre de l'appli ou dans une fenêtre mpv à part pour l'outil.
- `crates/mpv-engine` : libmpv chargée à l'exécution, et son rendu vers une image (`render.rs`).
- `crates/iptv-app` : l'interface zgx. `crates/iptv-cli` : l'outil `iptv`, à garder pour les agents.

## Décidé et validé

- **zgx est retenu.** Test vidéo fait sur le PC du propriétaire : film à 24 i/s et mire à 60 i/s affichés à 2560x1217, aucune image perdue, décodage par la carte graphique (`d3d11va-copy`). Le plan B, GPUI, est abandonné.
- L'application s'ouvre chez lui, son vrai compte Xtream marche, un film se lit dans la fenêtre mpv.
- Pas encore essayé chez lui : une chaîne en direct, la reprise, l'épisode suivant.

## À faire, dans cet ordre

L'ordre a été proposé au propriétaire, qui ne l'a pas encore validé : le lui confirmer.

### 1. Aligner les écrans sur le site

Fait pour tous les écrans : barre latérale, accueil, page d'une source, catégories, recherche, fiches, listes, réglages, ajout d'une source. Reste à vérifier que Windows prend la bonne graisse d'Inter : le texte y paraissait plus gras que demandé.

Écarts voulus par le propriétaire : les réglages n'ont pas de cartes, le message d'une liste vide est au milieu de toute la page, et le guide (EPG) n'est plus affiché ; `Engine::guide` et `Target::CatchUp` restent pour y revenir.

Une chaîne a sa page (`screens/channel.rs`) : lecteur et sélecteur virtualisé des chaînes de la catégorie.

L'application est en anglais, à la demande du propriétaire, avec les mots du site quand il en a. Les erreurs du moteur aussi, puisqu'elles s'y affichent ; seul l'outil en ligne de commande reste en français.

Le site a encore, et l'appli non : la bande-annonce et, pour un film ou un épisode, copier l'adresse du flux ou l'ouvrir dans un autre lecteur (fait pour une chaîne).

Les couleurs de `ui.rs` ont deux valeurs, une par thème, prises dans `index.css`. Changer de thème redessine toute la fenêtre.

Les animations passent par `motion.rs` : zgx n'a pas de transitions en Rust. Trois pièges de zgx :

- un bouton sans `.hover()` reçoit au survol le fond `BUTTON_HOVER` du thème, qui efface celui posé par `reactive_style` : partir de `ui::plain` ;
- un second `reactive_style` sur la même vue remplace le premier ; sur un `component`, les deux s'ajoutent ;
- les boutons latéraux de la souris sont `Other(4)` et `Other(5)`.

### 2. Le lecteur dans la fenêtre

Fait, d'après `desktop-player.tsx` et `shortcuts.ts` du site. À essayer sous Windows : fluidité, plein écran, écran qui reste allumé pendant la lecture.

Le curseur se cache avec les boutons sous Windows seulement (`native.rs`) : zgx ne sait pas le faire.

### 3. Nettoyer

- Supprimer `spikes/video-gpui`, puis `spikes/video` et `spikes/commun` une fois leur code repris, et `.github/workflows/tests-video.yml`. Déplacer `spikes/media/test.mp4`, dont se sert `outils/faux_fournisseur.py`.
- Mettre à jour le `README`.

### Petits défauts connus

- À l'ajout d'une source, une réponse 404 du fournisseur s'affiche telle quelle. Dire que l'adresse ou le compte est peut-être faux, ou que le fournisseur a un raté (c'était le cas chez le propriétaire).
- La construction télécharge `libmpv-2.dll` (version LGPL) depuis la version stable publiée par `mpv-player/mpv`, le dépôt officiel. Pour changer de version, modifier `LIBMPV_URL` et `LIBMPV_SHA256` ensemble dans les trois workflows.

## Vérifier son travail

- `python3 outils/faux_fournisseur.py` imite un fournisseur sur `http://127.0.0.1:8098`.
- Sous Linux sans écran : `libdbus-1-dev`, `libmpv2`, `xvfb`, `openbox`, `xdotool`, `libxkbcommon-x11-0` et `imagemagick`. Lancer l'appli dans `dbus-run-session`, avec `IPTV_DOSSIER` pour un dossier jetable et `IPTV_MPV="vo=x11,ao=null"`. Les comptes y sont oubliés à la fermeture.
- `cargo fmt`, `cargo clippy --all-targets -- -D warnings` et `cargo test`, avec les `-p` indiqués dans le `README`.
- GitHub Actions, workflow **Interface** : construit `IPTV-0.1.N.exe` (l'appli en un seul fichier, un par version poussée) et `ouverture-windows` (une photo de l'appli ouverte sous Windows). Les essais sous Windows, c'est le propriétaire qui les fait.
