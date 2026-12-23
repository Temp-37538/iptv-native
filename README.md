# iptv-native

Lecteur IPTV natif en Rust, sans serveur : interface zgx, lecture mpv, données locales.

Le dépôt contient l'application, son moteur, un outil en ligne de commande pour l'essayer, et les tests vidéo. L'application affiche la vidéo dans sa propre fenêtre ; l'outil en ligne de commande l'ouvre dans une fenêtre mpv à part.

## Application

`crates/iptv-app`, avec zgx. Accueil et reprise, chaînes, films, séries, recherche, favoris, à regarder plus tard, réglages, plusieurs sources.

### La lancer sous Windows

1. Onglet **Actions**, workflow **Interface**, dernière exécution : télécharger `IPTV-0.1.N.exe`. Chaque version poussée a le sien, gardé 90 jours.
2. Le lancer : rien à installer ni à extraire. Pour mettre à jour, remplacer le fichier par le nouveau ; les données restent.

L'exe contient `libmpv-2.dll` et le dépose au premier lancement dans `%LOCALAPPDATA%\iptv-native\mpv`. Une construction sans la variable `IPTV_LIBMPV` ne le contient pas : elle le cherche à côté du programme.

Windows peut afficher un avertissement, le programme n'étant pas signé : « Informations complémentaires », puis « Exécuter quand même ». Si rien ne s'ouvre, la raison est dans `%LOCALAPPDATA%\iptv-native\erreur.txt`.

### Raccourcis

- `Ctrl + F` ou `Ctrl + K` : recherche.
- `Ctrl + B` : replier ou déplier la barre latérale.
- `Alt + ←` ou le bouton précédent de la souris : retour.
- Un clic sur une chaîne : sa page, où elle se lance avec, à côté, les autres chaînes de sa catégorie. `p` et `n` passent à la précédente et à la suivante. Quitter la page arrête la lecture. Sous l'image : copier son lien, l'ouvrir ailleurs (ce lien contient les identifiants du compte), la garder pour plus tard, l'ajouter aux favoris. Le cœur de sa case l'ajoute aux favoris.
- Un film ou un épisode se lit dans sa fiche ; la quitter arrête la lecture. En plein écran, la croix arrête et revient à la fiche, le bouton en bas à droite sort seulement du plein écran. Pour une chaîne, la croix ramène à sa page.
- Dans le lecteur : espace ou `k` pour la pause, `←` `→` ou `j` `l` pour reculer et avancer de 10 s, `↑` `↓` pour le volume, `m` pour couper le son, `f` ou un double clic pour le plein écran, Échap pour en sortir puis fermer.

### Comment c'est fait

- `app.rs` : l'état partagé par les écrans. Tout ce qui attend le réseau ou la base passe par un fil de travail.
- `screens/` : un fichier par écran, `ui.rs` : les couleurs, les polices et les petits éléments repris du site.
- `media.rs` : les affiches, gardées dans `%LOCALAPPDATA%\iptv-native\images` (400 Mo au plus, les plus anciennes partent d'abord).
- `toaster.rs` : les messages en bas à droite, avec « Undo » quand l'action s'annule.
- `playback.rs` : ce qui est en cours de lecture. `screens/player.rs` : le lecteur et ses boutons, `video.rs` : l'image de mpv envoyée à la carte graphique.
- `crates/iptv-player` : la lecture (reprise, épisode suivant, chaîne qui coupe), partagée avec l'outil en ligne de commande.

Polices Inter et Instrument Serif (licence OFL), icônes Lucide (licence ISC) : les licences sont à côté des fichiers, dans `crates/iptv-app/assets`.

## Moteur

- `crates/iptv-core` : fournisseur (Xtream et M3U), catalogue, recherche, favoris, reprise de lecture, réglages. `Engine` est le point d'entrée.
- `crates/mpv-engine` : lecture avec libmpv.
- `crates/iptv-cli` : l'outil `iptv`.

### Où vont les données

- Sous Windows, tout est dans `%LOCALAPPDATA%\iptv-native\iptv.db`, un fichier SQLite.
- Les identifiants sont dans le Gestionnaire d'identification de Windows, jamais dans ce fichier ni dans les messages d'erreur.
- Les adresses d'un fichier M3U contiennent souvent les identifiants : elles sont chiffrées dans la base, avec une clé gardée dans le même coffre.

### L'essayer sous Windows

1. Onglet **Actions**, workflow **Moteur**, dernière exécution : télécharger `moteur-iptv` et extraire tout le contenu.
2. Lancer `iptv.exe`, puis taper `ajouter`.
3. Une fois le catalogue téléchargé : `chercher spider man`, puis `lire 1`. `aide` donne toutes les commandes.

### Règles reprises de moderniptvplayer

Classement de la recherche, détection des catégories adultes, lecture des fichiers M3U, seuil « vu » à 92 %, épisode suivant, conversion d'un M3U refusé (HTTP 884) en compte Xtream. Les différences voulues :

- une série garde tous ses épisodes, même si le fournisseur oublie une saison dans sa liste ;
- les épisodes spéciaux (saison 0) passent après les autres ;
- pour un M3U `get.php`, changer de mot de passe ne perd ni les favoris ni la progression ;
- un catalogue vide ou incomplet ne remplace jamais celui qui est déjà là.

### Développer

```
cargo test -p iptv-app -p iptv-core -p iptv-player -p iptv-cli
cargo clippy -p iptv-app -p iptv-core -p iptv-player -p iptv-cli --all-targets -- -D warnings
```

Sous Linux, l'application et l'outil oublient les comptes en se fermant : seul le coffre de Windows est géré. L'application y demande aussi une session D-Bus. `IPTV_DOSSIER` choisit un autre dossier de données.

## Tests vidéo

Question : mpv peut-il afficher sa vidéo dans la fenêtre du framework, avec des boutons par-dessus, de façon fluide sous Windows ?

- `spikes/video` : test 1, avec zgx (le choix préféré).
- `spikes/video-gpui` : test 1 bis, avec GPUI (le plan B).
- `spikes/commun` : ce que les deux partagent.

### Lancer sous Windows

1. Onglet **Actions**, workflow **Tests video**, dernière exécution : télécharger `test-1-zgx` et `test-1bis-gpui`.
2. Extraire chaque archive dans son dossier et lancer le `.exe`. `test.mp4` démarre tout seul.
3. Pour un vrai flux : coller l'adresse dans la fenêtre du test 1, ou lancer `test-video-gpui.exe "http://..."`.

La ligne du bas donne les chiffres. Le test est réussi si « affichées » reste proche du nombre d'images de la source, en fenêtre comme en plein écran, avec le son. En cas d'échec au démarrage, le message est dans `erreur.txt`, à côté du programme.

### Limites connues

mpv dessine ici en mémoire (`sw`), puis l'image est envoyée à la carte graphique. C'est la voie la plus simple, pas la plus rapide : en 4K elle peut saturer. Cette version de libmpv sait aussi dessiner directement en Direct3D 11, ce qui sera l'étape suivante si besoin.
