# Velours

Une petite table de mixage pour Windows : elle embellit ta voix et règle le son de ton casque, sans avoir besoin de la carte graphique.

- **Ma voix** : 10 styles (Studio, Podcast, Radio…), basses, chaleur, clarté, hauteur, anti-bruit par IA (RNNoise).
- **Changer ma voix** : 14 vraies transformations (Démon, Alien, Autotune, Robot, Femme, Enfant, Monstre…), sans écho. La note et la taille de la gorge se règlent séparément.
- **Ambiance** : 9 lieux (Concert, Grotte, Téléphone, Mégaphone…), réverb et écho.
- **Dans ton vrai micro** : garde ton micro habituel dans Discord ou en jeu, les effets sont déjà dedans. Velours fermé, il redevient normal.
- **Voix Studio NVIDIA** (en option) : avec une carte RTX 3060 ou mieux et [NVIDIA Broadcast](https://www.nvidia.com/broadcast-app/) 2.3, un bouton fait passer ta voix par leur IA. Elle ne peut pas aller dans ton vrai micro : la rallumer y met tes effets en pause.
- **Mon casque** : 10 styles (Musique, Basses +, Rap, Jeu, Film…) pour tout le son du PC.
- **Près de l'heure** : la croix cache la fenêtre, Velours continue. Clique sur son icône pour le rouvrir, clic droit pour quitter.
- **Mises à jour** : clique sur « Version » en bas à droite.

## Installer

1. Télécharge [Velours.exe](https://github.com/ogalax796-ai/velours/raw/main/Velours.exe). L'appli n'est pas signée : si Windows affiche un écran bleu, clique sur « Informations complémentaires », puis « Exécuter quand même ».
2. Ouvre Velours, va dans « Réglages », choisis ton micro et clique sur « Mettre les effets dans ce micro ». Accepte la fenêtre de Windows : le son se coupe quelques secondes.
3. Dans Discord ou ton jeu, choisis ce même micro. C'est tout.
4. Pour régler aussi le son de ton casque, clique sur « Créer « Velours Audio » » au même endroit.

### Ce que ça change sur ton PC

Pour aller dans ton vrai micro, Velours ajoute un petit module au moteur de son de Windows, dans `C:\Program Files\Velours`. Son code est dans le dossier [module](module). Il n'est pas signé par Microsoft : si Windows le refuse, Velours remet tout comme avant et ne touche pas aux protections de Windows. Le bouton « Retirer », dans les Réglages, l'enlève complètement. Clique dessus avant de supprimer Velours.

« Velours Audio » vient de [Voicemeeter](https://www.voicemeeter.com), de VB-Audio. C'est un « donationware » : tous les dons sont bienvenus. Laisse l'application Voicemeeter fermée : Velours emprunte sa sortie son.

## Fabriquer soi-même

Avec [Rust](https://rustup.rs) : `cargo build --release`. Le script `publier.ps1` fabrique aussi le module du micro (`module`, copié dans `assets/module.dll`), puis prépare `Velours.exe` et `version.txt`.

## Licence

[MIT](LICENSE). RNNoise a sa propre licence : [LICENCE-RNNOISE.txt](LICENCE-RNNOISE.txt).
