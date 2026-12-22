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
- `crates/iptv-player` : lecture dans une fenêtre mpv à part, partagée avec l'outil.
- `crates/mpv-engine` : libmpv chargée à l'exécution, et son rendu vers une image (`render.rs`).
- `crates/iptv-app` : l'interface zgx. `crates/iptv-cli` : l'outil `iptv`, à garder pour les agents.

## Décidé et validé

- **zgx est retenu.** Test vidéo fait sur le PC du propriétaire : film à 24 i/s et mire à 60 i/s affichés à 2560x1217, aucune image perdue, décodage par la carte graphique (`d3d11va-copy`). Le plan B, GPUI, est abandonné.
- L'application s'ouvre chez lui, son vrai compte Xtream marche, un film se lit dans la fenêtre mpv.
- Pas encore essayé chez lui : une chaîne en direct, la reprise, l'épisode suivant.

## À faire, dans cet ordre

L'ordre a été proposé au propriétaire, qui ne l'a pas encore validé : le lui confirmer.

### 1. Aligner les écrans sur le site

Comparer chaque écran, captures côte à côte. Barre latérale d'abord (`components/ui/sidebar.tsx`, `app-sidebar.tsx`, `nav-main.tsx`, `nav-projects.tsx`) :

- texte des liens en graisse 400, 500 seulement pour la page ouverte (l'appli met 500 partout) ;
- fond de la page ouverte en `--sidebar-accent` plein, texte en `--sidebar-accent-foreground` (l'appli met un brun transparent) ;
- liens de 32 px de haut, icônes de 16 px, titres de groupe en 12 px graisse 500 (l'appli : 38 px, 17 px) ;
- vérifier que Windows prend la bonne graisse d'Inter : le texte y paraît plus gras que demandé.

Accueil, catégories, chaînes, favoris et à regarder plus tard suivent les dispositions du site. Le guide (EPG) n'est plus affiché, à la demande du propriétaire ; `Engine::guide` et `Target::CatchUp` restent pour y revenir.

Inventé sans modèle, à revoir face au site : les réglages, les textes. Manque aussi le thème clair, qui existe sur le site.

### 2. Le lecteur dans la fenêtre

- Modèle : `components/desktop-player.tsx`, `components/video-player.tsx` et `lib/player/shortcuts.ts` du site. Mêmes boutons, disposition et raccourcis.
- Le code qui dessine l'image de mpv dans zgx est dans `spikes/video` et `spikes/commun`, avec `mpv-engine/src/render.rs`.
- Garder de `iptv-player` : la reprise, l'enregistrement de la position, l'épisode suivant et les nouveaux essais d'une chaîne qui coupe.
- Pause, avance, volume, sous-titres, langue, plein écran, épisode suivant.

### 3. Nettoyer

- Supprimer `spikes/video-gpui`, puis `spikes/video` et `spikes/commun` une fois leur code repris, et `.github/workflows/tests-video.yml`. Déplacer `spikes/media/test.mp4`, dont se sert `outils/faux_fournisseur.py`.
- Mettre à jour le `README`.

### Petits défauts connus

- À l'ajout d'une source, une réponse 404 du fournisseur s'affiche telle quelle. Dire que l'adresse ou le compte est peut-être faux, ou que le fournisseur a un raté (c'était le cas chez le propriétaire).
- La construction télécharge `libmpv-2.dll` depuis les versions publiées de `moderniptvplayer` : ne pas supprimer ce dépôt.

## Vérifier son travail

- `python3 outils/faux_fournisseur.py` imite un fournisseur sur `http://127.0.0.1:8098`.
- Sous Linux sans écran : `libdbus-1-dev`, `libmpv2`, `xvfb`, `openbox`, `xdotool` et `imagemagick`. Lancer l'appli dans `dbus-run-session`, avec `IPTV_DOSSIER` pour un dossier jetable et `IPTV_MPV="vo=x11,ao=null"`. Les comptes y sont oubliés à la fermeture.
- `cargo fmt`, `cargo clippy --all-targets -- -D warnings` et `cargo test`, avec les `-p` indiqués dans le `README`.
- GitHub Actions, workflow **Interface** : construit `iptv-native` (l'exécutable) et `ouverture-windows` (une photo de l'appli ouverte sous Windows). Les essais sous Windows, c'est le propriétaire qui les fait.
