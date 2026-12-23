# Velours

Une petite table de mixage pour Windows : elle embellit ta voix et règle le son de ton casque, sans avoir besoin de la carte graphique.

- **Ma voix** : 10 styles (Studio, Podcast, Radio…), basses, chaleur, clarté, hauteur, anti-bruit par IA (RNNoise).
- **Changer ma voix** : 14 vraies transformations (Démon, Alien, Autotune, Robot, Femme, Enfant, Monstre…), sans écho. La note et la taille de la gorge se règlent séparément.
- **Ambiance** : 9 lieux (Concert, Grotte, Téléphone, Mégaphone…), réverb et écho.
- **Voix Studio NVIDIA** (en option) : avec une carte RTX 3060 ou mieux et [NVIDIA Broadcast](https://www.nvidia.com/broadcast-app/) 2.3, un bouton fait passer ta voix par leur IA.
- **Mon casque** : 10 styles (Musique, Basses +, Rap, Jeu, Film…) pour tout le son du PC.
- **Près de l'heure** : la croix cache la fenêtre, Velours continue. Clique sur son icône pour le rouvrir, clic droit pour quitter.
- **Mises à jour** : clique sur « Version » en bas à droite.

## Installer

1. Télécharge [Velours.exe](https://github.com/ogalax796-ai/velours/raw/main/Velours.exe). L'appli n'est pas signée : si Windows affiche un écran bleu, clique sur « Informations complémentaires », puis « Exécuter quand même ».
2. Installe [VB-CABLE](https://vb-audio.com/Cable/), ouvre Velours et clique sur « Renommer en « Velours Micro » ». Choisis ensuite « Velours Micro » comme micro dans Discord, OBS ou ton jeu.
3. Pour les réglages du casque, installe aussi [Voicemeeter](https://vb-audio.com/Voicemeeter/) et laisse-le fermé : Velours emprunte sa sortie son.

## Fabriquer soi-même

Avec [Rust](https://rustup.rs) : `cargo build --release`. Le script `publier.ps1` prépare `Velours.exe` et `version.txt`.

## Licence

[MIT](LICENSE). RNNoise a sa propre licence : [LICENCE-RNNOISE.txt](LICENCE-RNNOISE.txt).
