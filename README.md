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

Options du jeu pour les essais : `--solo`, `--host`, `--join CODE`, `--autopilot`.

## Pilotage

Les chasseurs volent comme des avions (`Body::fly_plane`) : ils s'inclinent
vite, virent en tirant sur le manche, glissent un peu vers l'extérieur et ne
s'arrêtent jamais. Une aile basse suffit à amorcer un virage vers elle. Le
pilotage « simple » (`Body::fly_flat`) tourne à plat vers la souris ; la touche
C passe de l'un à l'autre en vol. Les pilotes de l'ordinateur volent en avion.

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
