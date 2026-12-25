# Space Battle

Jeu de bataille de flottes spatiales, multijoueur, hébergé par un des joueurs,
sur un moteur maison écrit en Rust.

## État : étape 2, premier combat jouable

- `crates/battle_core` : simulation de la bataille (vol, tirs, dégâts localisés,
  pilotes de l'ordinateur), envoi trié et compressé de son état à chaque joueur,
  prédiction du vaisseau du joueur. Ce code n'ouvre aucune connexion.
- `crates/session` : l'hôte, qui fait tourner la bataille sur son propre fil, et
  les liaisons entre joueurs. `internet` relie les PC directement et
  gratuitement avec iroh, sans compte ; une autre liaison (Steam par exemple)
  peut s'ajouter à côté en suivant `link.rs`.
- `crates/game` : la fenêtre, l'affichage (wgpu), le son (kira), les menus (egui).
- `crates/loadtest` : test de charge avec des joueurs simulés.
- `crates/launcher` : le lanceur donné aux joueurs, qui installe la dernière version
  publiée puis démarre le jeu.

## Lancer

```sh
cargo run --release -p game
cargo test
cargo run --release -p loadtest
```

Version Windows depuis Linux (il faut `mingw-w64`) :

```sh
cargo build --profile dist --target x86_64-pc-windows-gnu -p game
```

## Publier une version

```sh
outils/publier.sh 0.12 SpaceBattle-0.12-windows.zip
```

L'archive contient `SpaceBattle/space-battle.exe`. Le script la dépose sur la branche
`versions`, où tous les lanceurs la prennent à leur prochaine ouverture (quelques minutes
d'attente possibles, le temps que GitHub rafraîchisse son cache).

Le lanceur installe le jeu dans `%LOCALAPPDATA%\SpaceBattle`. Sans connexion, il démarre la
version déjà installée. Il ne se met pas à jour lui-même : l'adresse de `version.txt`
(`LAST` dans `crates/launcher/src/lib.rs`) ne doit donc pas changer. Pour le fabriquer :

```sh
cargo build --profile dist --target x86_64-pc-windows-gnu -p launcher
```

`SPACE_BATTLE_LAST`, donnée à la compilation, remplace cette adresse pour les essais.

## Options

Options du jeu pour les essais : `--solo`, `--host`, `--join CODE`, `--autopilot`.

## Pilotage

Cinq pilotages au choix, avec les touches 1 à 5 en vol (`crates/game/src/pilot.rs`) :

1. **Viseur libre** : la souris montre où aller, le vaisseau suit et s'incline.
2. **Virage assisté** : la souris est un manche. Rien ne ramène à l'horizontale.
3. **Avion** : il faut s'incliner puis tirer sur le manche (`Body::fly_plane`).
4. **Apesanteur** : la souris vise, les touches poussent dans toutes les directions,
   et le vaisseau garde son élan.
5. **Mixte** : la souris vise comme en 4, le vaisseau avance et s'incline comme en 2.

En 2 et 5, le clic droit freine d'un coup et fait pivoter plus vite ; le relâcher
propulse le vaisseau vers l'avant (`Body::fly_agile`).

Dans tous, les canons pivotent jusqu'à 8° autour du nez (`AIM_CONE`). L'aide à
la visée, que l'on peut couper, dirige les tirs vers une cible proche du viseur ;
avec un manche, le vaisseau accompagne aussi le mouvement de cette cible.
Le test `aiming_help_makes_shots_land` mesure l'effet avec un joueur simulé.

## Limites connues

- Les relais publics d'iroh, utilisés quand deux PC ne peuvent pas se joindre
  directement, sont prévus pour le développement et ont un débit limité. Avant
  une vraie sortie, il faudra un autre relais.
- La partie s'arrête si l'hôte la quitte.

## Mesures de l'étape 1, 22 décembre 2026

12 s de combat, 40 ms ± 15 de délai dans chaque sens, 2 % de pertes, processeur
Xeon à 2,3 GHz, un seul cœur utilisé par l'hôte. L'écart est celui entre ce que
voit un joueur et la réalité au même instant, à moins de 500 m, sur un écran de
1920 pixels, avant tout lissage.

| Bataille | Envoi de l'hôte | Calcul par image (16,7 ms disponibles), médiane / 99 % | Écart médian / 95 % |
|---|---|---|---|
| 40 joueurs, 300 vaisseaux, 30 paquets/s de 1000 octets | 9,8 Mbit/s | 1,8 / 3,1 ms | 0,6 / 4,7 px |
| 40 joueurs, 300 vaisseaux, 20 paquets/s de 1000 octets | 6,5 Mbit/s | 1,4 / 2,7 ms | 1,7 / 13 px |
| 64 joueurs, 600 vaisseaux, 30 paquets/s de 1200 octets | 18,7 Mbit/s | 4,2 / 7,3 ms | 2,8 / 17 px |
| 64 joueurs, 600 vaisseaux, 60 paquets/s de 1000 octets | 31,3 Mbit/s | 7,0 / 11,9 ms | 0,9 / 5,5 px |

Non mesuré : les relais de Steam, de vraies connexions internet, l'affichage 3D
sur le PC de l'hôte et les personnages à bord des vaisseaux.
