# Velours

Une petite table de mixage pour Windows : elle embellit ta voix et règle le son de ton casque, sans carte graphique.

- **Ma voix** : 10 styles (Studio, Podcast, Radio…), basses, chaleur, clarté, hauteur, anti-bruit par IA (RNNoise).
- **Mon casque** : 10 styles (Musique, Basses +, Rap, Jeu, Film…) pour tout le son du PC.
- **Mises à jour** : clique sur « Version » en bas à gauche.

## Installer

1. Télécharge [Velours.exe](https://github.com/ogalax796-ai/velours/raw/main/Velours.exe). L'appli n'est pas signée : si Windows affiche un écran bleu, clique sur « Informations complémentaires », puis « Exécuter quand même ».
2. Installe [VB-CABLE](https://vb-audio.com/Cable/), puis choisis « CABLE Output » comme micro dans Discord, OBS ou ton jeu.
3. Pour les réglages du casque, installe aussi [Voicemeeter](https://vb-audio.com/Voicemeeter/) et laisse-le fermé : Velours emprunte sa sortie son.

## Fabriquer soi-même

Avec [Rust](https://rustup.rs) : `cargo build --release`. Le script `publier.ps1` prépare `Velours.exe` et `version.txt`.

## Licence

[MIT](LICENSE). RNNoise a sa propre licence : [LICENCE-RNNOISE.txt](LICENCE-RNNOISE.txt).
