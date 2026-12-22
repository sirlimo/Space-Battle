# Space Battle

Jeu de bataille de flottes spatiales, multijoueur, hébergé par un des joueurs,
sur un moteur maison écrit en Rust.

## État : étape 1, cœur réseau

- `crates/battle_core` : simulation de la bataille (vol, tirs, dégâts localisés,
  pilotes de l'ordinateur) et envoi trié et compressé de son état à chaque joueur.
  Ce code n'ouvre aucune connexion : il produit et lit des paquets, qui passeront
  par Steam dans le jeu.
- `crates/loadtest` : test de charge avec des joueurs simulés, sur de vraies
  connexions UDP locales, avec un délai et des pertes ajoutés.

## Lancer

```sh
cargo test
cargo run --release -p loadtest
cargo run --release -p loadtest -- --players 64 --frigates 20 --fighters 580 --bytes 1200
```

## Mesures du 22 décembre 2026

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
