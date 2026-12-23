# Velours

Une petite table de mixage pour Windows : elle embellit ta voix et règle le son de ton casque, sans avoir besoin de la carte graphique.

- **Ma voix** : 10 styles (Studio, Podcast, Radio…), basses, chaleur, clarté, hauteur, anti-bruit par IA (RNNoise) qui coupe aussi le clavier entre tes phrases.
- **Changer ma voix** : 14 vraies transformations (Démon, Alien, Autotune, Robot, Femme, Enfant, Monstre…), sans écho. La note et la taille de la gorge se règlent séparément.
- **Ambiance** : 9 lieux (Concert, Grotte, Téléphone, Mégaphone…), réverb et écho.
- **Dans ton vrai micro** : garde ton micro habituel dans Discord ou en jeu, les effets sont déjà dedans. Velours fermé, il redevient normal.
- **Voix Studio NVIDIA** (en option) : avec une carte RTX 3060 ou mieux et [NVIDIA Broadcast](https://www.nvidia.com/broadcast-app/) 2.3, un bouton fait passer ta voix par leur IA. Elle ne peut pas aller dans ton vrai micro : la rallumer y met tes effets en pause.
- **Mon casque** : 10 styles (Musique, Basses +, Rap, Jeu, Film…) pour tout le son du PC, directement dans ton vrai casque. « Son cinéma 3D » ouvre le son autour de toi ; un clic l'éteint.
- **Près de l'heure** : la croix cache la fenêtre, Velours continue. Clique sur son icône pour le rouvrir, clic droit pour quitter.
- **Mises à jour** : clique sur « Version » en bas à droite.

## Installer

1. Télécharge [Velours.exe](https://github.com/ogalax796-ai/velours/raw/main/Velours.exe). L'appli n'est pas signée : si Windows affiche un écran bleu, clique sur « Informations complémentaires », puis « Exécuter quand même ».
2. Ouvre Velours et va dans « Réglages ». Choisis ton micro et clique sur « Mettre les effets dans ce micro ». Accepte la fenêtre de Windows : le son se coupe quelques secondes.
3. Fais pareil pour ton casque, avec « Mettre les réglages dans ce casque ».
4. Dans Discord ou ton jeu, garde ton micro et ton casque habituels. C'est tout.

### Ce que ça change sur ton PC

Pour aller dans ton vrai micro et ton vrai casque, Velours ajoute un petit module au moteur de son de Windows, dans `C:\Program Files\Velours`. Son code est dans le dossier [module](module). Il n'est pas signé par Microsoft : si Windows le refuse, Velours remet tout comme avant et ne touche pas aux protections de Windows. Le bouton « Retirer », dans les Réglages, l'enlève de chaque appareil. Clique dessus avant de supprimer Velours.

Velours n'installe rien d'autre. Si tu avais Voicemeeter ou VB-CABLE seulement pour Velours, tu peux les désinstaller, sauf VB-CABLE si tu utilises la Voix Studio NVIDIA : elle en a besoin pour sortir vers tes amis.

## Fabriquer soi-même

Avec [Rust](https://rustup.rs) : `cargo build --release`. Le script `publier.ps1` fabrique aussi le module du micro (`module`, copié dans `assets/module.dll`), puis prépare `Velours.exe` et `version.txt`.

## Licence

[MIT](LICENSE). RNNoise a sa propre licence : [LICENCE-RNNOISE.txt](LICENCE-RNNOISE.txt).
