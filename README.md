<p align="center">
  <img src="docs/logo.png" width="96" height="96" alt="">
</p>

<h1 align="center">Bruitage</h1>

<p align="center">
  <strong>La soundboard polyphonique pour Windows.</strong><br>
  Plusieurs sons à la fois, envoyés dans ton vrai micro, déclenchés au clavier même en jeu.
</p>

<p align="center">
  <a href="https://github.com/Augaton/bruitage/releases/latest"><img src="https://img.shields.io/github/v/release/Augaton/bruitage?label=version&color=e0a046" alt="Dernière version"></a>
  <a href="https://github.com/Augaton/bruitage/actions/workflows/ci.yml"><img src="https://github.com/Augaton/bruitage/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078d6" alt="Windows 10 et 11">
  <img src="https://img.shields.io/badge/fait%20en-Rust-b7410e" alt="Fait en Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-MIT-3fb950" alt="Licence MIT"></a>
</p>

<p align="center">
  <a href="https://github.com/Augaton/bruitage/releases/latest"><strong>Télécharger</strong></a> ·
  <a href="#premiers-pas">Premiers pas</a> ·
  <a href="#questions-fréquentes">Questions fréquentes</a> ·
  <a href="CONTRIBUTING.md">Contribuer</a>
</p>

<p align="center">
  <img src="docs/fonctionnement.svg" width="100%" alt="Un raccourci déclenche un son dans Bruitage, qui le joue dans ton casque et l'ajoute à ta voix dans ton vrai micro : Discord et les jeux l'entendent sans réglage.">
</p>

Bruitage joue tes bruitages, répliques et musiques pendant que tu parles sur Discord, en jeu ou en
stream. Les autres les entendent comme s'ils sortaient de ton micro, mêlés à ta voix, sans micro
virtuel à configurer. Un seul exe d'environ 13 Mo, sans installation.

> Bruitage s'appelait **Soundpad Improved** jusqu'à la version 0.3. Il n'est affilié ni à Soundpad
> ni à Leppsoft ; il sait seulement lire la bibliothèque de Soundpad pour l'importer.

## Sommaire

- [Fonctionnalités](#fonctionnalités)
- [La fenêtre](#la-fenêtre)
- [Installation](#installation)
- [Premiers pas](#premiers-pas)
- [Gestes et raccourcis](#gestes-et-raccourcis)
- [Envoyer les sons aux autres](#envoyer-les-sons-aux-autres)
- [Données et sauvegarde](#données-et-sauvegarde)
- [Questions fréquentes](#questions-fréquentes)
- [Désinstaller](#désinstaller)
- [Compiler depuis les sources](#compiler-depuis-les-sources)
- [Architecture](#architecture)
- [Contribuer](#contribuer)
- [Licence](#licence)

## Fonctionnalités

**Jouer**

- **Plusieurs sons à la fois**, et le même son plusieurs fois par-dessus lui-même. Un limiteur évite
  la saturation quand ils s'empilent.
- **Réglage en direct de chaque son en cours** : volume, vitesse (et hauteur), position, boucle, pause.
- **Comportement par son** quand on le relance : le superposer, le redémarrer, ou l'arrêter
  (bascule). L'option « un seul son à la fois » reproduit le fonctionnement de Soundpad.
- **Des fondus** : « Tout arrêter » (bouton ou raccourci) fait descendre les sons en un tiers de
  seconde au lieu de les couper net, et chaque son a son fondu d'entrée et de sortie (jusqu'à 5 s),
  réglés dans « Modifier le son ». Un son en boucle ne monte qu'à son premier tour et ne s'estompe
  pas à la fin (il dessinerait un trémolo) ; un fondu fait aussi partie du son partagé avec tes amis.
- **Volumes égalisés** : les sons trop forts sont baissés, les faibles remontés.
- **Découpe sur la forme d'onde** : tu glisses le début et la fin, le résultat se relance aussitôt
  dans ton casque, et le fichier n'est pas touché.
- **Départ immédiat** : le silence au début des fichiers est coupé, et les sons à raccourci sont
  décodés d'avance.

**Au clavier, même en jeu**

- **Un raccourci global par son**, plus « tout arrêter », « pause / reprise de tout », « monter » et
  « baisser le volume des sons en cours », « couper / reprendre l'appli rejouée » et « couper /
  reprendre mes micros » (un bip le confirme au casque ; avec le filtre, ta voix reste celle de
  Windows : seuls les micros ajoutés se coupent). Toutes les touches marchent, Pause et F13 à F24 comprises.
- **Un raccourci par catégorie** qui joue un de ses sons au hasard, jamais deux fois le même de suite.
- **Des raccourcis qui se suspendent** : une touche (« Suspendre / reprendre les raccourcis »), les Réglages
  ou un clic droit sur l'icône près de l'horloge rendent toutes les touches aux autres applis sans quitter
  Bruitage. Seule la touche qui les reprend reste prise. Un rappel s'affiche en bas à droite tant que ça
  dure ; au prochain lancement, les raccourcis marchent.

**Envoyer aux autres**

- **Rejouer une appli en direct** : le son d'un navigateur, d'un lecteur ou d'un jeu passe dans ton
  micro (Windows 10 2004 ou plus récent). Un navigateur est capté en entier, tous onglets compris. Le
  choix se fait sur des tuiles (icône, nom, titre d'une fenêtre) : d'abord les applis qui ont du son,
  puis les autres applis ouvertes. Choisir une appli la rejoue aussitôt ; elle est entourée, et son
  icône reste dans la colonne de droite. Une appli encore muette est captée à son premier son.
- **Garder les 15 dernières secondes** de l'appli rejouée : elles deviennent un nouveau son, prêt à
  découper. Retirer ce son efface aussi son fichier.
- **Les sons dans ton vrai micro** : un filtre Windows les ajoute au micro, et toutes les applis les
  entendent (Discord, jeux, OBS…) sans réglage de leur côté.
- **Ou le câble virtuel VB-Cable**, avec ta voix mélangée par l'appli.
- **Appuyer pour parler** : si ton jeu ou Discord n'ouvre le micro que sur une touche, donne-la dans les
  Réglages (« Ce que les autres entendent ») : Bruitage la tient pendant qu'un son part vers les autres,
  et la lâche juste après.
- **Réduction de bruit sur ta voix** (RNNoise), avec le filtre comme avec le câble : le micro se
  ferme quand tu ne parles pas (ventilateur, clavier, souffle), et les sons ne sont pas touchés,
  contrairement à la suppression de bruit de Discord.
- **Modificateur de voix**, avec le filtre micro seulement : trente-deux styles (robot, démon, fantôme,
  mégaphone, talkie-walkie, grotte…), avec leur intensité. Les sons ne sont pas touchés, et un raccourci l'active ou le coupe, avec un bip.
  La page « Voix » (icône micro du rail) montre une icône par voix.
- **Plusieurs micros** : jusqu'à quatre micros de plus (un invité, un instrument) se mélangent à ce
  que les autres entendent, chacun avec son volume, son bouton pour le couper et son niveau. Avec le
  filtre, ils s'ajoutent à côté des sons ; avec un câble virtuel, à côté de ta voix, qui a sa bande
  aussi (volume, niveau, coupure). Ils passent bruts ; un interrupteur par micro les débarrasse du
  bruit, pour une voix.
- **Baisse automatique** des sons et de l'appli rejouée pendant que tu parles, toi ou l'un des micros
  ajoutés.
- **Un vumètre** montre ce que les autres entendent, et **« M'écouter »** te le fait entendre au
  casque.

**Mixer**

- **Une table de mixage**, comme celle de Voicemeeter : chaque source (les sons, ta voix, chacun des
  micros ajoutés, l'appli rejouée) a sa bande, avec son volume, son vumètre, son muet (micros et
  appli), son solo, et des boutons qui disent où elle va : « Moi » (ton casque), « Autres » (ce que
  les autres entendent), et les sorties ajoutées. Sans rien toucher, rien ne change : les sons vont
  au casque et aux autres, tout le reste aux autres seulement. Tu peux t'entendre dans ton casque,
  entendre un micro d'invité sans l'envoyer aux autres, ou garder un son pour toi seul.
- **Le solo** t'isole une source au casque, même si elle n'y est pas envoyée. Il ne change jamais ce
  que les autres entendent, et il n'est gardé nulle part : au prochain lancement, tout s'entend.
  Les écoutes (l'aperçu d'un son, « écouter » en ligne) restent audibles pendant un solo.
- **Des sorties en plus** : jusqu'à deux (« Sortie 3 », « Sortie 4 ») sur n'importe quelle sortie
  audio, pour des enceintes ou pour un câble virtuel qu'OBS écoute : un son de stream sans ta voix,
  par exemple. Chaque sortie a son volume, son vumètre et son muet. Un appareil ne sert qu'une fois :
  celui du casque ou du câble ne peut pas être ajouté, il jouerait tout en double. Un micro et l'appli
  ne sont captés que s'ils vont vers une sortie ouverte. Avec le filtre, ta voix reste celle de
  Windows : elle n'a pas de bande, et ne peut pas être envoyée ailleurs.

**Organiser**

- **Des profils**, un par jeu ou par soirée, choisis par la pastille en haut du rail de gauche. Un profil
  retient le mixage (volumes, envois, micros ajoutés, réduction de bruit, effet de voix, baisse automatique) et les
  catégories qu'il met de côté, avec leurs sons et leurs raccourcis : une catégorie décochée
  disparaît, sauf ses sons qui sont aussi dans une catégorie cochée ; les sons sans catégorie et les
  catégories créées ensuite restent affichés partout. Changer de profil charge son mixage, et celui
  qu'on quitte garde ses réglages. Le raccourci « Passer au profil suivant » (Réglages) le fait en
  jeu, avec un bip. « Par défaut » est la bibliothèque d'avant le premier profil : il affiche tout.
  Un raccourci reste unique dans toute la bibliothèque, profils compris. Les périphériques (casque,
  câble, sorties ajoutées), l'appli rejouée, son muet, la coupure de ta voix, le solo et le muet
  d'une sortie ne font pas partie d'un profil ; et si tes micros sont coupés
  (« Couper / reprendre mes micros »), ceux du profil qui arrive le sont aussi.
- **Une image par son**, prise sur Voicemod Tuna à l'import ou choisie par toi.
- **Une bibliothèque entre amis**, sur ton propre serveur et sur invitation : écouter (au casque
  seulement), ajouter, partager un son ou plusieurs d'un coup. Seule la partie jouée d'un son découpé
  est envoyée. Voir [server/](server/README.md).
- **Import de Soundpad en un clic** : sons, catégories et raccourcis. Le fichier de Soundpad est
  seulement lu, jamais modifié.
- **Sons en ligne** : colle le lien d'un son Voicemod Tuna ou MyInstants, ou d'un fichier audio, et
  l'appli le télécharge sous son titre.
- **Catégories** à renommer (clic droit, ou F2) et à ranger dans ton ordre en les glissant.
- **Favoris, recherche** insensible aux accents, tri par titre, par sons les plus joués
  ou dans ton ordre (glisse un son pour le déplacer). Le tri choisi est gardé, comme la taille de la
  fenêtre.
- **Sélection de plusieurs sons** pour les ranger, les mettre en favori ou les retirer d'un coup.
- **Un retrait s'annule** : le bouton « Annuler » reste 10 secondes et remet les sons à leur place, avec
  leurs catégories, leur raccourci et leur image.
- **Changer de PC** : Réglages, « Exporter… » copie la bibliothèque, ses fichiers audio et ses images
  dans un dossier ; « Importer… » les ajoute à la bibliothèque de l'autre PC.
- **Sons introuvables retrouvés** : indique le dossier où tes fichiers ont été déplacés.

**Toujours là**

- **Zone de notification** : fermer la fenêtre la range près de l'horloge, les raccourcis restent
  actifs. L'appli peut se lancer avec Windows.
- **Mises à jour signalées** : un bouton apparaît quand une nouvelle version est publiée.

## La fenêtre

- **À gauche** : tous les sons, les favoris, la bibliothèque en ligne et les catégories (le `+` en crée
  une). Clic droit sur une catégorie : la renommer, la supprimer, ou son raccourci, qui joue un de ses
  sons au hasard ; elle se déplace en la glissant. En bas, les réglages, et un bouton quand une
  nouvelle version est publiée.
- **Au centre, en haut** : la recherche (Ctrl+F), « Ajouter des sons » (fichiers, lien, Soundpad) et le
  tri (« Mon ordre » permet de glisser les sons).
- **Au centre** : les sons en tuiles, avec leur image, leur raccourci et leur étoile. Un clic joue ;
  la barre turquoise suit la lecture et « ×2 » compte les instances. Clic droit ou `•••` pour modifier.
  Ctrl ou Maj + clic pour sélectionner.
- **En bas, au milieu** : une pastille de boutons ronds : « Tout arrêter », le grand micro qui coupe
  ou remet tout ce que les autres entendent, « M'écouter », et le dernier son cliqué (un clic le
  rejoue). À gauche de la pastille, qui t'entend : « Les autres t'entendent » avec le niveau envoyé,
  ou « Toi seul entends les sons » avec le bouton qui règle le problème.
- **À droite** : le dernier son cliqué, comme Voicemod montre celui qu'on a choisi : son image, son
  titre, son raccourci, son volume de départ, son mode (réglage général, superposer, redémarrer,
  bascule), sa vitesse, l'étoile des favoris, et « Découper et régler… » qui ouvre l'éditeur. Dessous,
  les sons en cours (volume, vitesse, position, boucle, pause).
- **« Mixage », dans le rail de gauche** : une page à part, sur toute la largeur, en trois cartes
  (Entrées, Sources, Sorties) avec une bande verticale par source : boutons d'envoi en haut, vumètre
  à points et fader, puis muet et valeur ; le solo (S) est dans l'en-tête de la bande. Le jaune est
  ce que tu entends, le turquoise ce que les autres entendent. Double-clic sur un fader : retour à
  100 %. Les entrées : ta voix et les autres micros (« Micro en plus »). Les sources : « Sons » (un
  fader par sortie) et l'appli à rejouer (« Garder 15 s », croix pour la couper). Les sorties : le
  casque, les autres, et celles que tu ajoutes, chacune avec son fader, son muet et son niveau.
- **Les réglages** tiennent sur une page, du plus important au moins important : ce que les autres
  entendent, ta voix, la lecture des sons, les raccourcis globaux, le reste.

## Installation

1. Télécharge `Bruitage-<version>.exe` dans les
   [Releases](https://github.com/Augaton/bruitage/releases/latest). C'est un seul exe, pour Windows
   10 et 11 en 64 bits.
2. Lance-le. Il n'est pas signé : Windows SmartScreen peut afficher « Windows a protégé votre
   ordinateur ». Clique sur « Informations complémentaires », puis « Exécuter quand même ».

3. Au premier lancement, un assistant propose de **s'installer** (raccourci sur le Bureau et lancement avec
   Windows en option) : Bruitage se copie dans ton profil
   (`%LOCALAPPDATA%\Programs\Bruitage`), s'ajoute au menu Démarrer et à « Applications installées »,
   puis se relance. Pas de droits administrateur. « Pas maintenant » : l'exe marche tel quel, sans
   installation (Réglages, « Installer… » le propose de nouveau). Le fichier téléchargé n'est pas
   touché : tu peux le supprimer après l'installation.

### Mises à jour

Bruitage cherche une nouvelle version au lancement, puis toutes les six heures (une version
compilée depuis les sources ne cherche pas). Quand il y en a une, une icône avec un point turquoise
apparaît en bas du rail de gauche (« Mettre à jour vers… » s'affiche au survol) ; si la fenêtre est
rangée dans la zone de notification, une notification le dit une fois. L'icône ouvre une fenêtre qui explique ce qui va se passer
(Bruitage se ferme et se relance, les sons en cours s'arrêtent, la bibliothèque et les réglages ne
bougent pas) et mène à la page des nouveautés de la version. « Mettre à jour » télécharge le fichier
avec son avancement (taille et pourcentage), vérifie sa somme SHA-256, le remplace, puis relance. Si
une étape échoue, la fenêtre revient à la question et dit pourquoi : l'exe qui tourne reste en place.
Une version publiée sans fichier vérifiable n'est pas installée par l'appli : la fenêtre ouvre sa page.
Réglages, « Mises à jour », permet de vérifier tout de suite.

Chaque version publiée est compilée et testée par la [CI](.github/workflows/ci.yml) à partir de ce
dépôt, filtre micro compris.

**Mises à jour** : quand une version est publiée, une icône avec un point turquoise apparaît en bas
du rail de gauche (« Mettre à jour vers X » au survol). Un clic ouvre la fenêtre de la mise à jour,
qui télécharge la version, vérifie sa somme SHA-256 (publiée par GitHub), puis ferme Bruitage et
le relance. Rien d'autre n'est modifié : ta bibliothèque et tes réglages restent là où ils sont.

## Premiers pas

1. **Ajoute des sons** : « Importer depuis Soundpad » si tu l'utilisais, sinon glisse des fichiers
   ou des dossiers sur la fenêtre, ou colle (Ctrl+V) le lien d'un son.
2. **Choisis comment les autres t'entendent** : Réglages, « Ce que les autres entendent », **« Mon micro,
   avec le filtre »**, puis « Installer le filtre ». Windows demande l'autorisation administrateur, et le son
   du PC se coupe une seconde. Dans Discord, garde ton micro habituel.
3. **Coupe la suppression de bruit de Discord** (Krisp) : elle prend la musique pour du bruit et
   l'efface. À la place, allume dans Bruitage « Réduire le bruit de ma voix » (Réglages, « Ma voix »).
4. **Donne des raccourcis à tes sons** : clic droit sur un son, « Raccourci clavier global ».
   Préfère le pavé numérique, Pause, F13 à F24 ou une combinaison avec Ctrl ou Alt : la touche
   choisie n'arrive plus aux autres applis tant que Bruitage est ouvert, sauf si tu suspends les
   raccourcis.
5. **Ferme Soundpad** s'il tourne : deux applis ne peuvent pas prendre la même touche.

## Gestes et raccourcis

| Geste | Effet |
|---|---|
| Clic sur un son | Le joue, selon son comportement (superposer par défaut) |
| Alt+clic sur un son | L'écoute au casque seulement : les autres n'entendent rien. De nouveau, l'arrête |
| Clic droit, ou bouton `•••` | Modifier : titre, image, partie jouée et fondus, raccourci, catégories, partage. Le volume, la vitesse, le comportement et le favori se règlent dans la colonne de droite, qui montre ce son |
| Ctrl+clic, Maj+clic, Ctrl+A | Sélectionner plusieurs sons. Échap désélectionne |
| Glisser un son | Le ranger dans une catégorie, en le lâchant sur elle dans le rail (toute la sélection, s'il en fait partie) ; ou le déplacer, avec le tri « Mon ordre » et sans recherche en cours |
| Clic droit sur une catégorie | La renommer (F2), la supprimer (Suppr), ou lui donner un raccourci, qui joue un de ses sons au hasard |
| Glisser une catégorie | La déplacer dans le rail ; au clavier, Alt + Haut ou Bas |
| Glisser des fichiers ou dossiers | Les ajouter ; dans une catégorie ouverte, ils y sont rangés |
| Ctrl+V d'un lien, ou bouton lien | Ajouter le son d'une page Voicemod Tuna ou MyInstants, ou un fichier audio en ligne |
| Ctrl+F | Rechercher. Entrée joue le premier résultat, et le mot suivant remplace le précédent ; Échap efface |
| Clic sur l'icône de la zone de notification | Rouvrir la fenêtre ; clic droit pour « Tout arrêter », « Suspendre les raccourcis » ou « Quitter » |

## Envoyer les sons aux autres

**Le filtre micro (recommandé).** Comme Soundpad, Bruitage installe dans Windows un filtre audio
(un APO d'effet) sur ton micro lui-même : le service audio de Windows y ajoute les sons, et toutes
les applis reçoivent ce micro modifié.

- Le filtre se pose sur chaque micro branché dont l'emplacement d'effet est libre, ou tenu par
  Soundpad. Il prend alors la place de celui de Soundpad, qui n'envoie plus de son tant qu'il est là.
- Les micros qui ont déjà un effet du fabricant ne sont pas touchés.
- « Retirer le filtre » rend à chaque micro l'effet qu'il avait avant, celui de Soundpad compris.
- Sans Bruitage ouvert, le filtre laisse passer le micro tel quel, bruit compris.
- Le modificateur de voix se règle dans la page « Voix ». Les styles qui changent la hauteur ajoutent jusqu'à
  16 ms de retard, les autres aucun. Au-delà de 192 kHz, la voix n'est pas modifiée.
- La réduction de bruit marche quel que soit le format du micro dans Windows. Sa force se règle :
  douce (bruit atténué, 20 ms de retard), moyenne ou forte (micro fermé hors parole, 60 ms). Elle
  reconnaît la parole, pas la tienne en particulier : une autre voix près du micro passe aussi.

**Le câble virtuel VB-Cable.** Sans filtre, Bruitage joue dans ton casque et dans un câble audio
virtuel gratuit, que Discord écoute comme un micro.

1. Installe [VB-Cable](https://vb-audio.com/Cable/) (`VBCABLE_Setup_x64.exe` en administrateur),
   puis redémarre le PC.
2. Dans Bruitage, Réglages, « Ce que les autres entendent » : « Un câble virtuel (VB-Cable) ».
3. Dans Discord, périphérique d'entrée : **« CABLE Output (VB-Audio Virtual Cable) »**.
4. Ta voix passe alors par Bruitage : allume « Réduire le bruit de ma voix » (Réglages, « Ma voix ») si besoin.

## Données et sauvegarde

- La bibliothèque et les réglages sont dans `%APPDATA%\bruitage\library.json`.
- À chaque lancement, la bibliothèque est copiée dans `library.json.bak`. Une copie par jour est aussi
  gardée dans `%APPDATA%\bruitage\sauvegardes` (`library-2026-12-24.json`), telle qu'elle était au
  premier lancement de ce jour, pour les 7 derniers jours où Bruitage a servi. Après une erreur, quitte
  Bruitage (clic droit sur son icône, « Quitter ») et mets une de ces copies à la place de
  `library.json`. Elles gardent la liste des sons et les réglages, pas les images ni les fichiers audio.
- **Changer de PC** : Réglages, « Exporter… » crée un dossier « Bruitage » suivi de la date, avec
  `library.json`, les fichiers audio (`sons`) et les images. Copie-le sur l'autre PC, puis Réglages,
  « Importer… ». Les sons déjà là restent comme ils sont, et un raccourci déjà pris n'est pas repris.
  Dans une bibliothèque vide, les profils et les réglages suivent aussi. Ne suivent jamais : les
  périphériques, les micros et sorties ajoutés, et l'invitation « En ligne » (colle-la de nouveau). Un
  son dont le fichier est introuvable n'est pas exporté.
- `library.json` garde la version de Bruitage qui l'a écrite (`savedBy`). Une version plus ancienne
  (la 0.12 devant une bibliothèque écrite par la 0.13) l'ouvre sans rien enregistrer et le dit, au
  lieu d'effacer ce qu'elle ne connaît pas : mets Bruitage à jour. Le dernier numéro, celui de la
  compilation, ne compte pas.
- Les fichiers audio restent où ils sont : retirer un son ne supprime pas son fichier. Les sons
  ajoutés depuis un lien sont enregistrés dans `%APPDATA%\bruitage\sons`.
- Seule exception : les clips de « Garder 15 s », dans `%APPDATA%\bruitage\sons\clips`. Retirer le
  son efface le fichier, après confirmation et les 10 secondes où le retrait peut être annulé.
- Venant de Soundpad Improved, le dossier `%APPDATA%\soundpad-improved` est déplacé au premier
  lancement, et le lancement avec Windows suit.

**Formats** : mp3, wav, ogg, opus et webm (Vorbis ou Opus, dont les messages vocaux de Discord),
flac, m4a et aac, aiff.

**Réseau** : Bruitage ne se connecte qu'à GitHub, au démarrage, pour savoir si une version plus
récente existe, aux liens que tu lui donnes, et à la bibliothèque en ligne si tu en configures une
(le code d'invitation est chiffré par Windows dans `library.json` : il ne sert que sur ton PC et ton
compte, donc colle de nouveau ton invitation si tu changes de PC). Toujours en HTTPS, par le système de Windows (proxy
et certificats compris). Aucune télémétrie.

## Questions fréquentes

<details>
<summary><strong>Les autres n'entendent pas mes sons.</strong></summary>

- Mode filtre : Réglages, « Ce que les autres entendent ». Le cadre dans « Mon micro, avec le filtre »
  dit sur quels micros le filtre est actif, et s'il est en marche. Vérifie que Discord utilise l'un de ces micros.
- Coupe la suppression de bruit de Discord (Krisp) : elle efface la musique.
- Mode VB-Cable : dans Discord, l'entrée doit être « CABLE Output », pas ton micro.
- Le niveau de la carte « Les autres t'entendent » doit bouger quand un son joue.
</details>

<details>
<summary><strong>Mon jeu ou Discord est en « appuyer pour parler » : on n'entend pas mes sons.</strong></summary>

Réglages, « Ce que les autres entendent », « Appuyer pour parler » : choisis la même touche que dans le
jeu. Bruitage la tient pendant qu'un son joue pour les autres.

- C'est une touche du clavier, seule : ni bouton de souris, ni Ctrl, Alt ou Maj. Aucun raccourci de
  Bruitage ne peut s'en servir.
- Elle est vraiment pressée : dans le champ de texte d'une autre appli, une lettre s'écrit. Préfère une
  touche qui n'écrit rien.
- Avec un raccourci en Ctrl, Alt ou Win, elle attend que tu lâches ces touches (0,3 s au plus) : sinon,
  « Ctrl + V » collerait. Le tout début du son peut manquer aux autres.
- L'appli rejouée en direct ne la tient pas : seulement les sons.
- Si tu la tiens toi-même quand le son finit, elle peut se relâcher : appuie de nouveau.
- Un jeu lancé en administrateur ne la reçoit pas, et certains jeux ignorent ou interdisent une touche
  simulée : vérifie leurs règles. Sans touche choisie, Bruitage n'appuie jamais sur rien.
</details>

<details>
<summary><strong>Une touche est barrée en rouge sur un son.</strong></summary>

Une autre appli a déjà pris cette touche, souvent Soundpad resté ouvert. Ferme-la, ou choisis
une autre touche.
</details>

<details>
<summary><strong>Mon navigateur (ou une autre appli) est grisé dans « Choisir une appli ».</strong></summary>

C'est l'appli qui a lancé Bruitage, par exemple le navigateur d'où tu as ouvert le fichier
téléchargé. Bruitage en fait partie : la rejouer reprendrait son propre son. Clique sur « Relancer
Bruitage à part » dans la fenêtre du choix, ou ferme Bruitage et rouvre-le en double-cliquant sur
son fichier dans l'Explorateur.
</details>

<details>
<summary><strong>Mon raccourci empêche cette touche de marcher ailleurs.</strong></summary>

C'est le prix d'un raccourci global : Windows le donne à Bruitage avant les autres applis. Prends
des touches dont tu ne te sers pas ailleurs : pavé numérique, Pause, F13 à F24, ou Ctrl/Alt + touche.
</details>

<details>
<summary><strong>Comment quitter vraiment l'appli ?</strong></summary>

Fermer la fenêtre la range dans la zone de notification, près de l'horloge. Clic droit sur
l'icône, « Quitter ». On peut aussi décocher ce rangement dans les réglages.
</details>

<details>
<summary><strong>Un son affiche « Fichier introuvable ».</strong></summary>

Le fichier a été déplacé, renommé ou supprimé. Clic droit sur le son, « Chercher dans un
dossier… » : Bruitage retrouve les fichiers déplacés d'après leur nom, pour tous les sons
introuvables d'un coup.
</details>

<details>
<summary><strong>Windows dit que l'appli n'est pas reconnue, ou Defender la prend pour un cheval de Troie.</strong></summary>

L'exe n'est pas signé (un certificat de signature coûte cher pour un projet gratuit).
« Informations complémentaires », puis « Exécuter quand même ». Le code est entièrement dans ce
dépôt, et chaque exe publié est construit par la CI GitHub. Cet avertissement ne revient pas à
chaque mise à jour faite depuis l'appli : le fichier qu'elle écrit n'est pas marqué « téléchargé ».

Si Defender affiche `Trojan:Win32/…!ml` et retire le fichier, c'est un **faux positif** : le `!ml`
désigne une détection par apprentissage automatique, qui juge un fichier neuf, non signé et peu
téléchargé, sans l'avoir jamais vu. Bruitage fait en plus des gestes que font aussi les logiciels
malveillants : il contient le filtre micro (une DLL qu'il installe dans le système quand tu le
demandes), lance PowerShell (pour le filtre et la désinstallation), peut se lancer avec Windows si tu l'actives et se met à jour quand
tu cliques. Chaque nouvelle version, étant un fichier neuf, peut le déclencher de nouveau.

- **Vérifier le fichier** : la Release donne sa somme SHA-256 ; `Get-FileHash .\Bruitage-<version>.exe`
  (PowerShell) doit donner la même. `gh attestation verify .\Bruitage-<version>.exe -R Augaton/bruitage`
  prouve en plus qu'il sort de la CI de ce dépôt. Tu peux aussi le
  [compiler toi-même](#compiler-depuis-les-sources).
- **Le récupérer** : Sécurité Windows, Protection contre les virus et menaces, Historique de
  protection, l'élément, Actions, « Autoriser sur l'appareil » ; puis télécharge-le de nouveau.
  Après une mise à jour depuis l'appli, si Bruitage ne démarre plus, l'ancien exe est resté à côté
  du nouveau sous le nom `Bruitage.exe.old` : renomme-le en `Bruitage.exe`.
- **Le signaler à Microsoft** : [le portail d'envoi](https://www.microsoft.com/wdsi/filesubmission)
  (« développeur de logiciels », avec le fichier) peut faire retirer la détection pour ce fichier.
</details>

## Désinstaller

**Si tu as installé Bruitage** : quitte l'appli (clic droit sur son icône, « Quitter »), puis
Paramètres de Windows, Applications installées, Bruitage, Désinstaller. Une fenêtre propose de
retirer le filtre micro s'il est installé (chaque micro retrouve alors l'effet qu'il avait avant), et
de supprimer ta bibliothèque et tes réglages (non par défaut : ils sont retrouvés si tu réinstalles).

**Si tu utilises l'exe seul** :

1. Si tu as installé le filtre : Réglages, « Retirer le filtre ». Chaque micro retrouve l'effet
   qu'il avait avant.
2. Décoche « Lancer avec Windows », puis quitte l'appli (clic droit sur son icône, « Quitter »).
3. Supprime l'exe, et le dossier `%APPDATA%\bruitage` si tu ne veux pas garder ta bibliothèque.

## Compiler depuis les sources

Il faut Windows, [Rust](https://rustup.rs), [CMake](https://cmake.org) (pour libopus, le décodeur
Opus) et le g++ de [MSYS2](https://www.msys2.org) (UCRT64), dans le PATH.

```
native\build.cmd        # le filtre micro ; l'exe l'embarque si native\bin existe
cargo run --release     # ou cargo build --release : l'exe est dans target\release
```

Tests et vérifications, ceux que la CI passe :

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test                            # logique, mélangeur, limiteur, anneau du filtre, décodage
cargo test -- --ignored               # téléchargement réel depuis Voicemod Tuna et MyInstants
native\bin\test_apo.exe native\bin    # filtre micro de bout en bout, sans droits administrateur
```

Variables de test : `SPI_USER_DATA=<dossier>` isole le profil, et l'appli tourne alors à côté de
celle de tous les jours ; `SPI_MIC_SHM=Local\<nom>` remplace la mémoire partagée du filtre, pour la
tester avec `native\bin\test_apo.exe native\bin --listen Local\<nom> <secondes>` à la place
d'audiodg.

## Architecture

Bruitage est écrit en Rust : [egui](https://github.com/emilk/egui) pour l'interface,
[cpal](https://github.com/RustAudio/cpal) pour les sorties audio,
[symphonia](https://github.com/pdeljanov/Symphonia) et libopus pour le décodage,
[rubato](https://github.com/HEnquist/rubato) pour le rééchantillonnage. Le filtre micro est en C++.

| Fichier | Rôle |
|---|---|
| `src/main.rs` | Démarrage, une seule instance à la fois |
| `src/state.rs`, `src/state/` | L'état de l'appli et ses actions, partagés entre la fenêtre et le fil des raccourcis : un raccourci joue même fenêtre fermée. `state.rs` tient l'état, la sauvegarde et les raccourcis ; `state/` range le reste par sujet (lecture, audio et filtre, profils, bibliothèque, bibliothèque en ligne, mises à jour) |
| `src/ui/` | L'interface : `mod.rs` la fenêtre (avec `top_bar.rs` la barre du haut, `sidebar.rs` le rail de gauche, `grid.rs` les pads, `listing.rs` ce que la grille montre et ce qu'un clic sélectionne (sans egui, avec ses tests), `welcome.rs` la bibliothèque vide, `overlays.rs` les notifications et le dépôt de fichiers), `sound_panel.rs` la colonne de droite (avec `inspector.rs` le son cliqué en dernier, dessiné à partir d'un son seul, avec son test), `bar.rs` la barre du bas, `panel.rs` la page Mixage et qui entend les sons (avec `panel/inputs.rs` les entrées : ta voix et les micros ajoutés, `panel/replay.rs` l'application envoyée, `panel/playing.rs` les sons en cours), `voice.rs` la page Voix (icônes dans `res/voix.png`, dessinées dans `res/voix.svg`), `mixer.rs` les bandes des sons et des sorties, `strips.rs` ce qu'elles ont en commun, `dialogs.rs` ce que les fenêtres ont en commun (avec `dialogs/editor.rs` l'éditeur de son, `dialogs/settings.rs` les réglages, `dialogs/prompts.rs` les petites fenêtres : profil, application à envoyer, lien, raccourci d'une catégorie, confirmation), `widgets.rs` les petits composants (avec `widgets/buttons.rs` les boutons, `levels.rs` curseurs, faders et vumètres, `waveform.rs` la découpe d'un son, `pads.rs` les pads et les images, `rail.rs` les tuiles du rail de gauche, `forms.rs` le cadre des fenêtres, l'interrupteur et les cartes de réglages, `steps.rs` la barre et les étapes de l'installation et de la mise à jour), `theme.rs` couleurs, polices et icône, `capture.rs` la saisie d'un raccourci, `tray.rs` l'icône de la zone de notification |
| `src/audio/decode.rs` | Fichier vers PCM stéréo 48 kHz, silence de début coupé, gain d'égalisation |
| `src/audio/mixer.rs` | Les voix, rendues par chaque sortie avec son propre curseur ; et ce que chaque sortie prend de chaque source (envois, solo, muet) |
| `src/audio/engine.rs` | Le moteur audio : cache de décodage, commandes, états partagés et lecture des sons, jusqu'à quatre sorties (une copie du son de chaque source par sortie, chaque appareil a son horloge). Dans `engine/` : `devices.rs` le fil audio qui ouvre et rouvre les sorties et les micros, `dsp.rs` la chaîne de chaque sortie (volumes, micros ajoutés, baisse de l'application sous ta voix, limiteur), `mic.rs` ta voix et l'application captée (tuyau, porte, réduction de bruit RNNoise), `filter_feed.rs` l'envoi au filtre micro au rythme de 48 kHz |
| `src/audio/loopback.rs` | La capture du son d'une autre appli (WASAPI « process loopback ») et la liste des applis ouvertes, avec le titre de leur fenêtre |
| `src/appicon.rs` | L'icône d'une appli, lue dans son programme, pour les tuiles du choix de l'appli |
| `src/audio/ring.rs` | L'écriture dans la mémoire partagée du filtre (`native/shared.h`) |
| `src/hotkeys.rs` | Raccourcis globaux via l'API Windows `RegisterHotKey`, toutes touches comprises |
| `src/talk.rs` | La touche « appuyer pour parler » tenue pendant qu'un son part vers les autres |
| `src/filter.rs` | État du filtre, lu dans le registre ; installation et retrait, par `native/mic-filter.ps1` (embarqué avec la DLL) |
| `src/link.rs` | Un son depuis un lien : trouvé dans la page (schema.org, puis Open Graph), téléchargé en HTTPS seulement par WinHTTP, plafonné, gardé seulement s'il se décode |
| `src/images.rs`, `src/online.rs`, `server/` | Les images des sons, la bibliothèque entre amis et son serveur |
| `src/reg.rs` | Lire et écrire le registre de l'utilisateur (une valeur texte ou nombre, supprimer une valeur ou une branche), pour `installer.rs` et `autostart.rs` |
| `src/winutil.rs` | Ce que plusieurs modules demandent à Windows : SHA-256, dossiers système, PowerShell sans fenêtre (`run_script`, `quote`) |
| `src/autostart.rs` | Le lancement avec Windows (clé `Run` de l'utilisateur) |
| `src/installer.rs` | L'installation pour l'utilisateur (copie dans `%LOCALAPPDATA%\Programs\Bruitage`, raccourci du menu Démarrer, entrée de « Applications installées ») et `--uninstall` |
| `src/update.rs` | La mise à jour : lecture de la dernière Release, téléchargement par étapes (`Stage`), vérification de la somme SHA-256, remplacement de l'exe (celui qui tourne passe en `.old`, Windows le permet) |
| `src/ui/updater.rs` | La fenêtre de la mise à jour : la question, puis l'avancement étape par étape |
| `src/ui/wizard.rs` | L'assistant d'installation du premier lancement |
| `src/relaunch.rs` | Relancer l'exe par l'Explorateur (mise à jour, ou « Relancer Bruitage à part ») : l'instance qui ferme laisse une note, le nouvel exe attend sa fermeture avant de prendre la place. Sans PowerShell ; seul le retrait du dossier à la désinstallation en utilise un |
| `src/model.rs`, `src/model/`, `src/keys.rs`, `src/soundpad.rs`, `src/store.rs` | La bibliothèque (le dossier `model/` la range : réglages, bibliothèque, lecture du JSON, textes, audio, périphériques), les noms de touches, l'import Soundpad, les fichiers |
| `src/model/voice.rs` | Les styles du modificateur de voix, en réglages envoyés au filtre : en ajouter un ne demande pas de mettre le filtre à jour |
| `src/transfer.rs` | L'export de la bibliothèque dans un dossier, et sa lecture sur un autre PC |
| `native/apo.cpp` | Le filtre : un APO d'effet de point de terminaison chargé par `audiodg.exe`. Il réduit le bruit de la voix si l'appli le demande (`native/rnnoise/`), la transforme si un effet est choisi (`native/voicefx.h`), puis ajoute au micro le son lu dans la mémoire partagée, avec un rééchantillonnage qui suit la dérive entre l'horloge de l'appli et celle du micro |
| `native/mic-filter.ps1` | État, installation et retrait du filtre (registre du micro, sauvegarde de l'effet d'origine) |
| `build.rs`, `res/` | Embarque le filtre dans l'exe, et lui donne son nom, sa version, son éditeur, son icône (celle de `docs/logo.png`) et son manifeste |

**Sécurité du filtre.** PowerShell est pris dans System32 par son chemin complet. Il n'exécute le
script que s'il a l'empreinte SHA-256 de celui de l'exe. La DLL est vérifiée une fois copiée dans
Program Files, là où seuls les administrateurs peuvent écrire, avant que le service audio la charge.
Le filtre garde les noms internes qu'il avait sous le nom Soundpad Improved, pour que les filtres
déjà installés continuent de marcher.

## Contribuer

Les rapports de bug, idées et contributions sont les bienvenus. Lis [CONTRIBUTING.md](CONTRIBUTING.md)
avant d'ouvrir une pull request, et [SECURITY.md](SECURITY.md) pour signaler une faille. Les
changements de chaque version sont dans le [CHANGELOG](CHANGELOG.md).

## Licence

[MIT](LICENSE). Bruitage s'appuie sur des bibliothèques libres sous leurs propres licences, dont
egui (MIT ou Apache 2.0), cpal (Apache 2.0), symphonia (MPL 2.0), libopus (BSD), RNNoise par
nnnoiseless (BSD) et rubato (MIT ou Apache 2.0). Le filtre micro embarque
[RNNoise](native/rnnoise/) de Xiph.Org (BSD).
