# Space Battle

Jeu de bataille de flottes spatiales, multijoueur, hébergé par un des joueurs,
sur un moteur maison écrit en Rust.

## État : étape 3 en cours, escouades, frégates, vaisseaux mères et artillerie jouables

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

Trailers : avec `--features film`, `film.rs` filme des scènes écrites d'avance, image par image, et note les sons.
Les joueurs n'ont pas ce code.

Options du jeu pour les essais : `--solo`, `--host`, `--join CODE`, `--autopilot`.

## Pilotage

La souris est un manche et rien ne ramène à l'horizontale (`crates/game/src/pilot.rs`).
Le clic droit freine d'un coup et fait pivoter plus vite ; le relâcher propulse le
vaisseau vers l'avant (`Body::fly_agile`). Le clic de la molette zoome.

Les canons pivotent jusqu'à 8° autour du nez (`AIM_CONE`). L'aide à la visée, que l'on
peut couper, dirige les tirs vers une cible proche du viseur, et le vaisseau accompagne
en partie le mouvement de cette cible. Le test `aiming_help_makes_shots_land` mesure
l'effet avec un joueur simulé ; ses réglages sont les constantes `BEND` et `FOLLOW`.

## Frégates

On monte à bord en volant dans un hangar d'une frégate alliée libre (`Battle::hangar_near`), et on repart en
montant dans un chasseur du hangar (`World::change_ship`, `parts::mouth`). L'escouade suit et escorte la frégate.

- **Q / D** virent, **R / Ctrl** montent et descendent, **Z / S** règlent les gaz
  (`Body::fly_frigate`).
- La souris vise sans tourner le vaisseau ; **clic droit** zoome.
- **Clic gauche** désigne la cible principale. L'équipage tire l'artillerie (`ai::gunnery`) : quatre tourelles
  doubles, jusqu'à 5 km, 4 s de rechargement. Elles tournent vers la cible et chacune ne tire que si elle le peut :
  elles sont toutes sur le dessus et ne voient pas sous la coque, celles d'un bord pas de l'autre
  côté, et aucune droit derrière. Autour du viseur, un arc par tourelle montre son état.
- Douze canons antiaériens défendent la frégate seuls, par chargeurs entiers, jusqu'à
  900 m. Ils visent mal au début, puis de mieux en mieux tant qu'un chasseur reste à
  portée d'une frégate ennemie (`guns::exposure`) ; il se fait oublier en s'éloignant. Ils se partagent les chasseurs
  proches : trois canons au plus sur le même, six sur la cible du capitaine.
- **V** passe de la vue extérieure au pont de commandement, avec son équipage.
- **E** se lève du siège d'amiral, et l'équipage prend les commandes (`Input::stand`). On marche alors dans toute
  la frégate (**Z Q S D**, **Maj** pour courir), et **E** utilise ce qui est à portée : siège, ascenseur, chasseur,
  tourelle.

### À bord

`decks.rs` décrit le plan de chaque frégate : deux hangars, moteurs, trou noir, communications, radar, énergie,
boucliers, gravité, atelier, munitions, couloirs et ascenseur, avec une échelle vers chaque canon. Il dit aussi où
l'on peut marcher ; un test vérifie que tout se rejoint à pied. `mesh/rooms.rs` en tire les décors, `walk.rs` fait
marcher le joueur et bouger l'ascenseur, `scene::add_rooms` anime portes, cabine et équipage. Les sept salles des
systèmes sont encore des décors.

Une tourelle tenue par un joueur (`guns::Hand`) tire là où pointent ses canons ; l'équipage garde les autres.

Pour les tests : `--board` vole jusque dans un hangar, `AT=x,y,z` place alors le joueur ailleurs à bord, et
`--model angle,hauteur,x,-9,équipe,z` montre une salle.

### Lumière à bord

`lamps.rs` donne à chaque salle sa lumière (`mood`) et une grille de lampes sous son plafond : un point d'une salle
ne regarde que les quatre lampes autour de lui (`lighting` dans les shaders), et aucune lumière ne traverse les murs.
Les douze lampes les plus proches du joueur ont une carte d'ombre, dessinée d'en haut. Celles des quatre premières
suivent l'équipage, les portes et l'ombre du joueur lui-même ; les autres ne sont dessinées qu'une fois
(`Keeper`). Les réacteurs, hologrammes et pupitres éclairent aussi ce qui les entoure. « Ombres à bord » dans les
options retire les cartes d'ombre. Tout est calculé : il n'y a ni texture ni fichier de plus dans le jeu.

### Vaisseaux mères

Cinq fois la longueur d'une frégate : 1600 m. Les réglages de la partie en donnent zéro à deux par camp. Ils se
commandent, s'abordent et se défendent comme une frégate, et un tel vaisseau vaut 100 points. Détruit, il ne
revient pas, sauf dans une partie sans fin.

- `parts::Model` nomme les quatre grands vaisseaux, frégate et vaisseau mère de chaque camp. Tout ce qui dépend de
  la forme (coque, pièces, hangars, tourelles, salles, dessins) se cherche avec lui.
- Chaque canon est une batterie (`Mount::row`) : trois tourelles d'artillerie, ou quatre canons DCA, pour une seule
  pièce à détruire. Il y a ainsi autant de pièces que sur une frégate, ce que le réseau et les shaders demandent.
- Les deux coques sont dans `mesh/mothers.rs` et suivent les blocs de `parts::mother`. Les salles, dans
  `decks::mother`, sont les mêmes pour les deux camps : hangars de quarante-six mètres de haut, moteurs, grande
  place, galerie devant le trou noir, jardin, réfectoire, quartiers, salle de guerre, observatoire...
- Une navette fermée relie quatre stations (`Deck::track`, `Walker::move_shuttle`). Elle contourne le trou noir, et
  c'est le seul chemin vers l'avant du vaisseau. Dedans, **1** à **4** choisissent la station.

`--model` les montre avec les équipes 8 et 9, et `MOTHER=1` fait viser à `--board` le hangar d'un vaisseau mère.

**F9**, ou le menu Échap, active le mode dieu : invincible et ignoré par l'ordinateur (`Host::set_god`).
Il est réservé à celui qui héberge ou joue seul.

Un bouclier de 4000 points (`SHIELD`) prend les dégâts avant la coque et se recharge après
6 s sans être touché. Il suit la forme du vaisseau (`mesh::Shield`) et ne se voit qu'aux
endroits touchés.

Sans commande, une frégate revient à l'horizontale : elles servent de repère au joueur. Mais
elles se battent partout : elles apparaissent au hasard du côté de leur équipe, à toutes les
hauteurs (`post`), et celles de l'ordinateur ne montent ou descendent, à plat, que si leurs
canons n'ont pas l'angle. Chacune prend si possible une adversaire différente (`ai::command`).

Les frégates de l'ordinateur se tirent aussi dessus à l'artillerie. L'hôte et les joueurs
font tourner les canons avec le même code (`crates/battle_core/src/guns.rs`) : seules la
visée du capitaine et les salves passent par le réseau.

## Interface dans le vaisseau

Presque toutes les indications sont des objets du jeu, sans barres de vie. `instruments.rs`
dessine tous les écrans sur une même feuille (`mesh/displays.rs`), que `scene::add_displays` montre :

- dans le cockpit d'un chasseur (`mesh/cockpit.rs`), sur trois écrans (escouade, radar, intégrité), sur la vitre
  (vitesse, gaz, trou noir) et par un hologramme de la cible. Le manche et la manette suivent les commandes,
  des voyants s'allument et un petit globe tourne avec le trou noir ;
- sur le pont d'une frégate, en hologrammes autour du siège d'amiral et au-dessus d'une table, où les pièces du
  vaisseau prennent la couleur de leur état ;
- en vue extérieure, sur des panneaux qui flottent à côté du vaisseau.

`hud.rs` ne garde que ce qui sert à viser, les menus et les messages d'aide.

## Pièces destructibles

`parts.rs` donne à chaque vaisseau ses pièces, avec leur place, leur taille et leur vie :

- frégate : chaque moteur, chaque tourelle d'artillerie, chaque canon DCA, la passerelle et le trou noir ;
- chasseur : deux moteurs, deux canons et le trou noir.

Un tir touche la première chose sur son chemin, pièce ou coque (`parts::strike`). Le bouclier d'une frégate
prend tout tant qu'il tient ; ensuite la pièce prend les dégâts et la coque la moitié. Une pièce détruite le reste
jusqu'au prochain vaisseau. Sans passerelle une frégate ne tourne plus, sans moteurs elle dérive, sans trou noir
elle ne saute plus. L'ordinateur vise lui aussi les pièces (`ai::weak_spot`).

Chaque pièce a aussi son modèle à moitié détruit, tiré du modèle neuf (`mesh/wreck.rs`) : une grande morsure aux
bords rougeoyants, des tôles tordues, des poutres à nu. Les deux sont dans le même maillage, et `ship_vertex` ne
garde que celui qui convient, sans rien dessiner de plus. Le pont et son équipage sont dans `mesh/bridge.rs` ;
`scene::add_bridge` les anime.

## Règles d'une partie

`rules.rs` décrit ce que l'hôte choisit en créant une partie (`setup.rs` pour l'écran) : flottes et niveau des
pilotes de chaque camp, ailiers, taille du champ de bataille, écart, épaves, durée, score, renforts, délai de
retour, dégâts, boucliers, coques, trous noirs et tir ami. `World::with_rules` crée la bataille, `World::judge` dit
quand elle est finie, et l'hôte en relance une quinze secondes après avec les mêmes joueurs (`World::restart`).

Les joueurs reçoivent de temps en temps un résumé (`Brief`) : temps, score à atteindre, vaisseaux restants, vainqueur.
Quand il n'y a plus de renforts, un joueur détruit reprend un des derniers vaisseaux de son camp. S'il n'y a pas
assez de chasseurs pour les joueurs, la flotte s'agrandit (`World::enlist`) : un duel sans ordinateur est possible.

## Coque et épaves

La coque d'une frégate est découpée en 16 zones, huit tranches de chaque bord (`parts::zone_at`). Un tir abîme la
zone qu'il touche ; une zone percée montre l'intérieur du vaisseau, et la coque y perd une fois et demie plus.

Un vaisseau détruit laisse une épave (`wrecks.rs`). Il brûle d'abord en entier, 6 secondes pour une frégate et une
pour un chasseur, avec des explosions de plus en plus grosses qui partent du dernier coup. Puis il se disloque en
morceaux, sept ou quatre (`mesh/pieces.rs`), qui dérivent. Leur mouvement se calcule à partir de quelques octets :
l'hôte n'envoie chaque épave qu'une fois, jusqu'à ce qu'elle soit reçue. Percuter un morceau fait des dégâts, ceux
des frégates arrêtent aussi les tirs, et les pilotes de l'ordinateur les contournent. Il reste au plus les dix
dernières épaves de frégates et les quarante dernières de chasseurs, celles-ci pendant une minute.

## Trous noirs

Chaque équipe a sa frégate (`mesh/frigates.rs`) : les bleus une coque fine percée d'un tunnel, les rouges
« la Fourche », deux longues pointes. Les moteurs sont à l'arrière. Le trou noir est au milieu, avec deux
anneaux autour, et ne sert qu'aux longs trajets (`World::work_fold`). En 7 s (`FOLD_TICKS`), l'espace se
replie sur la frégate depuis son propre trou noir, elle quitte ce monde pendant 3 s (`AWAY_TICKS`), puis
réapparaît plus loin avec ses ailiers proches.
Le point d'arrivée se devine à l'avance. Il faut ensuite 3 minutes (`FOLD_REST`), ou 1 minute en entrant dans
la bataille. Un joueur maintient **G** pour choisir la distance, de 1,5 à 9 km dans la direction du viseur,
puis relâche. L'ordinateur s'en sert pour rejoindre une adversaire à plus de 3,6 km, ou pour s'éloigner
quand sa frégate est très abîmée (`ai::command`).

Un chasseur porte un tout petit trou noir dans un puits, derrière le pilote. **G** le fait foncer à
2400 m/s (`RUSH_SPEED`) sans téléportation, avec les ailiers en formation. Il s'arrête à 1 km du vaisseau
visé, devant une frégate, ou si on rappuie sur **G**. Il ne peut pas tirer pendant ce temps, puis
attend 2 minutes (`RUSH_REST`). L'ordinateur ne s'en sert pas.

L'image, dans `shaders.wgsl` :

- `unfold` replie l'espace autour d'une frégate qui voyage : tout ce qu'on voit dans la bulle, vaisseau
  compris, est attiré vers le centre et tourne (`add_trip`).
- `lens` dévie la lumière de 2 Rs / b, selon la distance de ce qui est derrière. La portée est
  limitée, pour que la bataille reste lisible.
- `orbit` suit les rayons autour du trou noir : l'arrière du disque se voit au-dessus et au-dessous,
  et le côté qui vient vers nous est plus brillant.
- Vu par celui qui voyage, le trajet a trois étapes (`battle::Journey`) : l'espace se resserre vers l'avant
  (`bend`, `sky_fragment`), puis un autre plan où l'on accélère (`beyond`), puis l'espace se rouvre.
- Ce qui entoure le joueur (pont, cockpit, son vaisseau) est dessiné à part (`Frame::near`) et posé sur l'image
  finie : rien ne le déforme.

`space-battle --model 145,26,360,0,1` montre une frégate seule : angle, hauteur, distance, avancée du saut
(1 au départ, jusqu'à 2 à l'arrivée), équipe. De -1 à -4, on voit le trajet depuis le pont, ou depuis le cockpit
avec l'équipe 2.

## Escouade

Chaque joueur mène quatre chasseurs de l'ordinateur (`World::recruit`). Un ailier
détruit revient de lui-même. Chacun a sa propre tâche (`Task`), que le joueur donne
avec ces touches (`crates/game/src/squad.rs`) :

- **F** verrouille l'ennemi le plus proche du viseur, ou le libère. Maintenue, elle
  verrouille toute une zone qui s'élargit, jusqu'à 8 cibles. **X** les libère toutes.
- **1** rappelle tout le monde en formation.
- **Espace** change le mode de la formation, sans rappeler personne :
  attaque (ils tirent sur les ennemis devant, verrouillés d'abord, sans quitter leur
  place) ou esquive (ils ne tirent pas et évitent les tirs).
- **2** envoie un ailier sur une cible verrouillée ; maintenue, tous se les répartissent.
  Chacun revient à sa tâche précédente une fois sa cible détruite.
- **3** envoie un ailier couvrir le joueur contre les chasseurs à moins de 1 km ;
  maintenue, tous ceux de la formation.
- **4** : tous ceux de la formation engagent chacun un ennemi, jusqu'au rappel.

Les tâches et les cibles voyagent avec les commandes du joueur (`Input::squad`), donc un
paquet perdu ne les perd pas. S'il ne reste plus de chasseur sans chef, une escouade est
incomplète.

## Groupes de l'ordinateur

Les chasseurs de l'ordinateur qui ne suivent aucun joueur volent par groupes de cinq au plus
(`crates/battle_core/src/groups.rs`). Un survivant isolé rejoint le groupe le plus proche.
Chaque seconde, un groupe reprend son arbre de décision (`decide`), première réponse valable :

1. la DCA a trouvé son réglage : se mettre hors de portée (`BreakOff`) ;
2. trop peu nombreux ou trop abîmés face aux ennemis : se replier vers une frégate alliée
   et attendre des renforts, 14 s au plus (`Withdraw`) ;
3. une frégate ennemie peu défendue : l'attaquer, un groupe à la fois (`Strike`) ;
4. des chasseurs ennemis à moins de 1,3 km : les engager (`Engage`), en formation jusqu'au
   contact, puis chacun le sien sans s'éloigner du chef de plus de 750 m environ ;
5. le groupe est dispersé : se regrouper (`Regroup`) ;
6. sinon, avancer en formation vers l'ennemi, chaque groupe vers un groupe adverse
   différent si possible (`Advance`).

Les chasseurs arrivent toujours en formation. Ceux qui sont détruits reviennent par groupes
entiers, là où il y a le moins de monde (`World::reinforce`).

Un chasseur choisit d'abord un ennemi que personne ne poursuit. Au plus trois chasseurs de
l'ordinateur poursuivent le même (`ai::seek`), sauf ordre direct d'un joueur à ses ailiers.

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

## Repères, couleurs et collisions

- Chaque équipe garde sa couleur pour tout le monde, coques, tirs et cadres (`team_light` dans `scene.rs`).
- On choisit son camp en créant ou en rejoignant une partie, et on en change dans le menu Échap (`Input::side`,
  `World::change_side`). Si l'hôte réunit tous les joueurs, ils suivent son camp.
- Les coques ont une livrée à plusieurs teintes, calculée par `livery` dans `shaders.wgsl` : bleu, plaques claires et
  lignes cyan d'un côté ; rouge, plaques sombres et lignes ambre de l'autre. Les chasseurs ont trois motifs
  (`pattern` dans `scene.rs`). `--model angle,hauteur,distance,0,2` à `7` les montre.
- Des cadres marquent les vaisseaux, seulement près du viseur (`markers` et `FOCUS` dans `hud.rs`) : le groupe de
  chasseurs le plus proche et, à part, la frégate la plus proche. Un cadre par chasseur jusqu'à 900 m, un par groupe
  avec son nombre jusqu'à 3,2 km, frégates jusqu'à 6,5 km. Depuis le pont, seulement à travers les vitres.
- Deux vaisseaux de même taille qui se touchent explosent (`collide` dans `sim.rs`). Un chasseur explose sur une
  frégate et l'abîme à peine. Les ailiers d'un joueur ne peuvent pas entrer en collision avec lui. Les pilotes de
  l'ordinateur s'évitent (`near_misses`, `elbow_room`, `give_way` dans `ai.rs`).
