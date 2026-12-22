# iptv-native

Lecteur IPTV natif en Rust, sans serveur : interface zgx, lecture mpv, données locales.

Pour l'instant, le dépôt contient seulement les tests de faisabilité.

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
