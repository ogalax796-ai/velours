# Velours

La table de mixage de ton PC, pour Windows. Elle nettoie et embellit ta voix, la transforme si tu veux, et règle le son de ton casque. Tout se passe dans ton vrai micro et ton vrai casque, sans câble virtuel. Le son est traité par le processeur : ta carte graphique reste libre pour tes jeux.

![Le mixeur de Velours](apercu/mixeur.png)

- **Mixeur** : un volume pour chaque application, et un bouton « Amis » pour leur faire écouter ta musique ou ton jeu. Six ambiances (Jeu, Appel, Stream, Musique, Film, Nuit) règlent tout d'un clic.
- **Micro** : 12 styles de voix (Studio, Podcast, Radio…) et un anti-bruit IA qui enlève le clavier, le ventilateur et l'écho de la pièce. La courbe se règle à la souris, sur ta voix en direct.
- **Voix** : 25 personnages. Pour Femme, Homme grave, Enfant, Bébé, Mamie, Vieillard et Bande-annonce, une IA fait redire tes mots par une vraie personne : six voix de femme et six voix d'homme au choix. Robot, Démon, Alien, Hélium… transforment ta propre voix. Tout se règle : hauteur, gorge, mélodie, grognement…
- **Effets** : 12 effets de studio (Autotune, Harmonies, Vocodeur, Saturation, Écho, Réverbe…) et 20 ambiances toutes faites.
- **Casque** : 12 styles (Musique, Basses +, Rap, Pas et tirs, Film…), une courbe, le cinéma 3D, un volume régulier, une balance.
- **À portée de main** : couper le micro, « Tester ma voix » pour t'écouter en boucle pendant que tu règles, « M'entendre » en direct, un raccourci clavier qui marche même en jeu.
- **Près de l'heure** : la croix cache la fenêtre, Velours continue. Clique sur son icône pour le rouvrir, clic droit pour quitter.
- **Mises à jour** : clique sur « Version », en bas à gauche.

| Micro | Voix |
|---|---|
| ![Le micro](apercu/micro.png) | ![Les personnages](apercu/voix.png) |
| **Effets** | **Casque** |
| ![Les effets](apercu/effets.png) | ![Le casque](apercu/casque.png) |

## Installer

1. Télécharge [Velours.exe](https://github.com/ogalax796-ai/velours/raw/main/Velours.exe). L'appli n'est pas signée : si Windows affiche un écran bleu, clique sur « Informations complémentaires », puis « Exécuter quand même ».
2. Ouvre Velours et va dans « Réglages ». Choisis ton micro et clique sur « Activer ». Accepte la fenêtre de Windows : le son se coupe quelques secondes.
3. Fais pareil pour ton casque.
4. Dans Discord ou ton jeu, garde ton micro et ton casque habituels. C'est tout.

La première fois que tu choisis une vraie voix, Velours télécharge ses 11 Mo tout seul. Ensuite, elle marche sans Internet, sur ton PC : ta voix n'est envoyée nulle part.

Si ton casque est réglé en 5.1 ou 7.1 dans Windows, passe-le en stéréo : Velours ne touche pas aux autres modes.

### Ce que ça change sur ton PC

Pour aller dans ton vrai micro et ton vrai casque, Velours ajoute un petit module au moteur de son de Windows, dans `C:\Program Files\Velours`. Son code est dans le dossier [module](module). Il n'est pas signé par Microsoft : si Windows le refuse, Velours remet tout comme avant et ne touche pas aux protections de Windows. Le bouton « Retirer », dans les Réglages, l'enlève de chaque appareil. Clique dessus avant de supprimer Velours.

Velours n'installe rien d'autre. Si tu avais Voicemeeter ou VB-CABLE seulement pour Velours, tu peux les désinstaller.

## Fabriquer soi-même

Avec [Rust](https://rustup.rs) : `cargo build --release`. Le script `publier.ps1` fabrique aussi le module (`module`, copié dans `assets/module.dll`), puis prépare `Velours.exe` et `version.txt`. L'anti-bruit lit `assets/voix.bin`, que `outils/voix.py` prépare à partir du modèle d'origine. Les vraies voix lisent `assets/vraies-voix.1.bin` et `.2.bin`, que prépare `outils/vraies_voix.py`.

## Licence

[MIT](LICENSE). L'anti-bruit IA est [DeepFilterNet 3](https://github.com/Rikorose/DeepFilterNet), de Hendrik Schröter, sous sa propre licence : [LICENCE-DEEPFILTERNET.txt](LICENCE-DEEPFILTERNET.txt).

Les vraies voix viennent de [Beatrice 2](https://huggingface.co/fierce-cats/beatrice-trainer), de Project Beatrice, sous licence MIT : [LICENCE-BEATRICE.txt](LICENCE-BEATRICE.txt). Les douze personnes ont lu des livres audio pour [LibriTTS-R](https://www.openslr.org/141/) (CC BY 4.0). N'utilise pas ces voix pour te faire passer pour quelqu'un.
