# Reprise du travail

État au 23 décembre 2026. À lire en entier avant de commencer, puis à tenir à jour.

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

Tout le travail part de `main`, où les PR 1 à 39 sont fusionnées. Chaque nouveau travail a sa branche et sa pull request, vers `main` ou empilées.

- `crates/iptv-core` : comptes, catalogue, recherche, favoris, reprise, base SQLite. Ses appels bloquent : toujours depuis un fil de travail (`App::watch`, `App::act`), et par `App::ask` ou `App::watch_page` pour ce qui interroge le fournisseur : la base n'attend jamais le réseau (`workers.rs`).
- `crates/iptv-player` : la lecture, dans la fenêtre de l'appli ou dans une fenêtre mpv à part pour l'outil.
- `crates/mpv-engine` : libmpv chargée à l'exécution, et son rendu vers une image (`render.rs`).
- `crates/iptv-app` : l'interface zgx. `crates/iptv-cli` : l'outil `iptv`, à garder pour les agents.

## Décidé et validé

- **zgx est retenu**, essayé sur le PC du propriétaire : film à 24 i/s et mire à 60 i/s affichés à 2560x1217, aucune image perdue, décodage par la carte graphique (`d3d11va-copy`).
- **Un seul exe, sans installation**, à chaque version poussée.
- **L'application est en anglais**, avec les mots du site quand il en a. Les erreurs du moteur aussi, puisqu'elles s'y affichent ; seul l'outil en ligne de commande reste en français.
- Chaque écran se vérifie en fenêtre agrandie et en fenêtre réduite, et vers 2560x1400.
- Écarts voulus avec le site : pas de cartes ni de choix du thème dans les réglages (il est dans la barre latérale), message d'une liste vide au milieu de toute la page, pas de tri, pas de flèche de retour dans l'en-tête, pas de bouton pour ouvrir dans un autre lecteur (on copie le lien), ni bleu ni rouge sur les favoris et « à regarder plus tard ».
- Le guide des programmes (EPG) n'est pas affiché ; `Engine::guide` et `Target::CatchUp` restent pour y revenir.
- Sans playlist, l'appli n'est pas accessible : `setup.rs` et `screens/welcome.rs` en font ajouter une, puis comptent les titres lus. Le chargement coupé, ou l'appli fermée avant la fin, reprend au même écran.
- Un film ou un épisode se lit dans sa fiche, une chaîne dans sa page (`screens/channel.rs`). Le picture in picture (`screens/pip.rs`) continue la même lecture dans une petite fenêtre.
- Chaque lien de la barre latérale rouvre sa partie là où elle a été laissée ; un nouveau clic remonte de la fiche à la catégorie, puis aux catégories. Toute page qui défile prend sa position dans `App::offset`, qui survit au changement de thème et s'oublie à la fermeture. Une chaîne quittée n'est jamais relancée : sa catégorie s'ouvre avec elle en vue.
- Le volume, la langue et les sous-titres choisis sont repris au contenu suivant.
- Le verrou adulte se retire avec le code à 4 chiffres choisi en le posant (`screens/adult_lock.rs`), gardé dans le coffre. Code oublié : le mot de passe d'une playlist, ou son adresse M3U complète.
- Sous le verrou, un titre dont la catégorie n'a pas de nom chez le fournisseur est caché aussi.
- Une adresse tapée sans `http://` ni `https://` est essayée en `https` seulement. Si le serveur ne le propose pas, l'appli demande d'écrire `http://`, avant tout envoi du compte.
- Le catalogue ne s'actualise que si l'utilisateur le demande (bouton à gauche des réglages, menu des playlists, réglages). Seul un catalogue jamais reçu en entier (playlist ajoutée ou compte changé, téléchargement coupé) se télécharge sans clic.

## Ce que le site a encore, et l'appli non

- La bande-annonce.

## Pièges

Les couleurs de `ui.rs` ont deux valeurs, une par thème, prises dans `index.css`. Changer de thème redessine toute la fenêtre.

Les animations passent par `motion.rs` : zgx n'a pas de transitions en Rust. Ses autres pièges :

- un bouton sans `.hover()` reçoit au survol le fond `BUTTON_HOVER` du thème, qui efface celui posé par `reactive_style` : partir de `ui::plain` ;
- un second `reactive_style` sur la même vue remplace le premier ; sur un `component`, les deux s'ajoutent ;
- il fait défiler par à-coups à la molette, et d'un coup au clavier ou quand on change la position : tout ce qui défile passe par `glide.rs` (`smooth`, ou `Glide` pour y aller depuis le code) ;
- une image agrandie est décodée de nouveau, et disparaît en attendant : `media.rs` la fait décoder dans la même trame. Sous le pointeur, passer par `media::growing_picture` ;
- un `switch` qui dépend de la taille de la fenêtre reconstruit ses champs, qui perdent le curseur : mettre les tailles dans un `reactive_style` ;
- les boutons latéraux de la souris sont `Other(4)` et `Other(5)` ;
- il ne sait ni cacher le curseur ni mettre la fenêtre en plein écran d'un coup sous Windows : `native.rs` et `native/place.rs` s'en chargent ;
- sous Windows, il s'arrête tant que l'on déplace ou redimensionne une fenêtre : `native/moving.rs` prend le relais, pour ce qui joue seulement ;
- sous Windows, l'animation d'ouverture dessine une fenêtre agrandie trop haut : `native/opening.rs` la retire, et cache la fenêtre jusqu'à sa première image. Pas après : agrandie juste après l'ouverture, elle disparaissait.

Les DLL de Windows ne se cherchent que dans son dossier système : option de l'éditeur de liens dans `build.rs`, puis `native/libraries.rs`, qui y tient aussi le ffmpeg de libmpv. L'essai qui lit une vidéo au milieu de fausses DLL et l'étape « Open it among decoys » le vérifient à chaque version.

La construction télécharge `libmpv-2.dll` (version LGPL) depuis la version stable publiée par `mpv-player/mpv`, le dépôt officiel. Pour changer de version, modifier `LIBMPV_URL` et `LIBMPV_SHA256` ensemble dans les deux workflows.

## Vérifier son travail

- `python3 outils/faux_fournisseur.py` imite un fournisseur sur `http://127.0.0.1:8098`.
- Sous Linux sans écran : `libdbus-1-dev`, `libmpv2`, `xvfb`, `openbox`, `xdotool`, `libxkbcommon-x11-0` et `imagemagick`. Lancer l'appli dans `dbus-run-session`, avec `IPTV_DOSSIER` pour un dossier jetable et `IPTV_MPV="vo=x11,ao=null"`. Les comptes y sont oubliés à la fermeture. Ajouter `ZGX_RENDERER=gpu` pour le rendu de Windows : sinon zgx dessine avec le processeur, et les défauts du rendu GPU ne se voient pas.
- `cargo fmt`, `cargo clippy --all-targets -- -D warnings` et `cargo test`, avec les `-p` indiqués dans le `README`.
- GitHub Actions, workflow **Interface** : construit l'exe (l'appli en un seul fichier, un par version poussée), `IPTV-1.1.0.exe` sur `main` et `IPTV-1.1.0-N.exe` ailleurs, et `ouverture-windows` (une photo de l'appli ouverte sous Windows). Le numéro est celui des cinq `Cargo.toml`, à changer ensemble à chaque sortie. Les essais sous Windows, c'est le propriétaire qui les fait.
