# Changements

Jusqu'à la 0.10.35, chaque push sur `main` publiait une Release : 0.3.8 était la huitième exécution
de la CI pour la 0.3. Depuis la 0.11, une Release est publiée en poussant un tag `v<version>`.

## 0.15.0-beta.3 — 30 décembre 2026

Version bêta, avec tout ce que contient la 0.15.0-beta.2.

- **Les titres des sons tiennent sur deux lignes** avant d'être coupés.
- **Suppr retire les sons sélectionnés**, après confirmation, et **Entrée enregistre** le titre d'un son.
- **« Déjà ajouté »** remplace « Ajouter » sur les sons en ligne que tu as déjà pris.
- **Corrigé : une recherche ne laisse plus de sons cachés dans la sélection.** « Retirer » les enlevait aussi.
- **Corrigé : la page « Voix » ne dit plus que les autres t'entendent** quand le filtre micro manque ou doit
  être mis à jour.
- **Une confirmation** avant de retirer un son du serveur, ou d'oublier l'invitation en changeant de serveur.
- **Les messages ne cachent plus** les boutons du bas, ni ceux des fenêtres ouvertes.
- **Bruitage pèse moins derrière un jeu** : sa fenêtre se redessine 5 fois par seconde au lieu de 30 quand elle
  n'est pas au premier plan, et plus du tout quand elle est réduite.
- **Moins de mémoire** : 256 Mo de sons décodés sont gardés au plus, au lieu de 768.
- **Démarrage plus léger** : l'état du filtre micro est lu sans lancer PowerShell.

## 0.15.0-beta.2 — 28 décembre 2026

Version bêta, avec tout ce que contient la 0.15.0-beta.1.

- **Les sons longs partent tout de suite**, sans attendre que tout le fichier soit décodé.
- **Corrigé : un double appui pendant qu'un son se charge ne le lance plus deux fois.** Il redémarre ou
  s'arrête, selon ton réglage.
- **Un fichier modifié sur le disque est relu** sans redémarrer Bruitage : passe la souris dessus, ou
  joue-le une fois.
- **Une sortie ou un micro occupé est réessayé tout seul**, et un micro ajouté qui lâche ne coupe plus ta voix.
- **L'appli rejouée garde sa stéréo.**
- **Copier le diagnostic**, en bas des réglages : l'état de l'audio et les dernières erreurs, à joindre à un
  rapport de bug.

## 0.15.0-beta.1 — 28 décembre 2026

Version bêta : elle n'est pas proposée à ceux qui ont la version stable.

- **Modificateur de voix**, avec le filtre micro : trente-deux styles (robot, démon, fantôme, mégaphone,
  talkie-walkie, grotte…), avec leur intensité. Une page « Voix », dans le rail de gauche,
  avec une icône par voix. Un raccourci l'active ou le coupe. Il faut d'abord
  « Mettre à jour le filtre ».
- **Serveur : un envoi ne bloque plus les autres.** La liste et l'écoute répondent pendant qu'un son
  s'écrit sur le disque.
- **Serveur : bien moins de mémoire.** Un son part par petits morceaux, au lieu d'être chargé en entier
  pour chaque ami qui le télécharge.
- **Serveur : 512 Mo par ami si rien n'est réglé** (`MAX_FRIEND_MB`), au lieu des 2 Go de tout l'espace. Un
  réglage déjà fait est gardé, comme les sons déjà envoyés.
- **Serveur : le programme est vérifié à l'installation** sur Pelican, avec la somme SHA-256 de GitHub.
  Réimporte l'egg pour en profiter.
- **Filtre micro plus résistant** : des données abîmées par un autre programme n'arrivent plus dans le micro.
  Réglages, « Mettre à jour le filtre ».
- **Moins d'écritures sur le disque** : jouer un son ne réécrit plus la bibliothèque à chaque fois, et les
  images des sons retirés du serveur sont effacées.

## 0.14 — 24 décembre 2026

Rien ne change par rapport à la 0.13.16. La 0.14 réunit ce que les versions 0.13.1 à 0.13.16, détaillées
plus bas, ont ajouté à la 0.13 :

- **Pendant une partie** : appuyer pour parler (Bruitage tient la touche du jeu ou de Discord pendant
  qu'un son part), les raccourcis qui se suspendent, Entrée qui joue le premier résultat de la recherche,
  Alt + clic pour écouter un son au casque seulement.
- **Ranger** : une catégorie se renomme et se déplace, un son s'y range en le glissant dessus, le tri et la
  taille de la fenêtre sont gardés.
- **Ne rien perdre** : « Retirer » s'annule, la bibliothèque est sauvegardée chaque jour, et elle s'exporte
  vers un autre PC.
- **Plus sûr et plus léger** : code d'invitation chiffré, chargement des DLL limité à System32, moins de
  mémoire pour les sons longs, une fenêtre plus fluide avec une grosse bibliothèque.

## 0.13.16 — 24 décembre 2026

- **Glisser un son sur une catégorie** du rail l'y range, quel que soit le tri. S'il fait partie d'une
  sélection, toute la sélection y va.
- **Corrigé : un fichier déjà dans la bibliothèque, déposé dans une catégorie ouverte, y est rangé.**
  L'appli répondait seulement « Ces sons sont déjà dans la bibliothèque ».

## 0.13.15 — 24 décembre 2026

- **Le tri et la taille de la fenêtre sont gardés** : à chaque lancement, le tri revenait à « Mon ordre » et
  la fenêtre à sa taille de départ. Une fenêtre agrandie se rouvre agrandie.

## 0.13.14 — 24 décembre 2026

- **Alt + clic sur un son l'écoute au casque seulement** : les autres n'entendent rien, et ce n'est pas
  compté dans « Les plus joués ». De nouveau Alt + clic, il s'arrête. Avant, il fallait ouvrir
  « Découper et régler… ».

## 0.13.13 — 24 décembre 2026

- **Entrée dans la recherche joue le premier résultat** : Ctrl+F, trois lettres, Entrée. Le champ garde le
  clavier et son texte est sélectionné : le mot suivant remplace le précédent, et Entrée rejoue le son.
- **Échap efface la recherche** : il ne faisait que quitter le champ.

## 0.13.12 — 24 décembre 2026

- **Appuyer pour parler** : quand un jeu ou Discord n'ouvre le micro que sur une touche, Bruitage peut la
  tenir pendant qu'un son part vers les autres. Elle se choisit dans les réglages, sous « Ce que les autres
  entendent » ; sans elle, rien ne change. Une touche du clavier, seule, qu'aucun raccourci n'utilise.
  Certains jeux ignorent ou interdisent une touche simulée : vérifie leurs règles.

## 0.13.11 — 24 décembre 2026

- **Renommer une catégorie** : clic droit, « Renommer… », ou F2. Elle garde ses sons et son raccourci ;
  avant, il fallait la recréer.
- **Ranger les catégories dans ton ordre** : glisse-les dans le rail de gauche, ou Alt + Haut ou Bas au
  clavier.

## 0.13.10 — 24 décembre 2026

- **Suspendre les raccourcis** : une touche à choisir dans les réglages, un interrupteur au même endroit,
  ou un clic droit sur l'icône près de l'horloge. Les touches reviennent aux autres applis sans quitter
  Bruitage ; seule celle qui reprend les raccourcis reste prise. Un rappel s'affiche en bas à droite de
  la fenêtre. Ce n'est pas gardé : au prochain lancement, les raccourcis marchent.

## 0.13.9 — 24 décembre 2026

- **Changer de PC** : dans les réglages, « Exporter… » copie la bibliothèque, ses fichiers audio et ses
  images dans un dossier, et « Importer… » les ajoute sur l'autre PC. Rien de ce qui y est déjà n'est
  remplacé ; une bibliothèque vide reprend aussi les profils et les réglages. Les périphériques et
  l'invitation « En ligne » ne suivent pas : le dossier peut être donné sans ouvrir ton serveur.

## 0.13.8 — 24 décembre 2026

- **« Retirer » s'annule** : après un retrait, un bouton « Annuler » reste 10 secondes. Les sons
  reviennent à leur place, dans leurs catégories, avec leur raccourci et leur image. Les clips de
  « Garder 15 s » ne sont effacés du disque qu'une fois ce délai passé.

## 0.13.7 — 24 décembre 2026

- **Une sauvegarde de la bibliothèque par jour** : `library.json.bak` est réécrit à chaque lancement,
  donc une erreur vue deux lancements plus tard était perdue. La bibliothèque du début de chaque jour
  est maintenant gardée dans `%APPDATA%\bruitage\sauvegardes`, pour les 7 derniers jours d'utilisation.

## 0.13.6 — 24 décembre 2026

- **Le code d'invitation est chiffré** : Windows le chiffre dans `library.json` et sa copie, pour ton
  compte et ton PC. Envoyer ce fichier à quelqu'un ne donne plus accès au serveur. En changeant de PC,
  colle de nouveau ton invitation ; Bruitage le dit s'il le faut. Une version plus ancienne la
  redemande aussi.
- **Serveur : une part de la place par ami** (`MAX_FRIEND_MB`, 2 Go si rien n'est réglé). Pour qu'un
  seul ne remplisse pas tout, donne plus que cela à `MAX_STORAGE_MB` (2 Go aussi si rien n'est réglé). `users` montre ce que chacun occupe. Ce qui est déjà envoyé reste.
- **Un serveur plein le dit** : l'appli répondait « fichier trop gros ».

## 0.13.5 — 24 décembre 2026

- **Les sons longs prennent beaucoup moins de mémoire en se chargeant** : 110 Mo au plus fort pour
  10 minutes de son, au lieu de 508. Le résultat est le même, à l'échantillon près.
- **La limite de 20 minutes vaut de nouveau pour toutes les fréquences** : la 0.13.1 l'abaissait
  au-delà de 96 kHz pour borner la mémoire, qui ne dépend plus de la fréquence du fichier.

## 0.13.4 — 24 décembre 2026

- **Le choix d'une appli à rejouer ne ralentit plus la fenêtre** : la liste des applis ouvertes et
  leurs icônes sont lues à part, et la fenêtre reste fluide pendant ce temps. À la première ouverture,
  « Recherche des applis ouvertes… » s'affiche un instant.

## 0.13.3 — 24 décembre 2026

- **Volumes plus fluides avec une grosse bibliothèque** : bouger un volume ou lancer un son ne recopie
  plus tous les sons et ne trie plus la liste pour rien. Avec 5 000 sons, un cran de volume demande
  0,1 ms au lieu de 1,5 ms (7 ms avec le tri par titre).
- **Dépendances surveillées** : elles sont comparées aux failles connues à chaque push et chaque semaine.

## 0.13.2 — 24 décembre 2026

- **Dépendances à jour** : la conversion de fréquence des sons (rubato 5.1), le serveur (tokio 1.55) et
  les actions qui compilent les Releases. Rien ne change à l'usage.

## 0.13.1 — 24 décembre 2026

- **Sécurité** : l'exe ne charge ses DLL que depuis System32, jamais un fichier du même nom posé à
  côté de lui (dans « Téléchargements », par exemple). Un son qui, une fois décodé, prendrait des
  gigaoctets (384 kHz) est refusé au lieu de fermer l'appli : au-delà de 96 kHz, la limite de
  20 minutes baisse en proportion. Une page faite pour bloquer la recherche d'un son est lue en une
  passe, et le titre qu'elle donne tient en 100 caractères.
- **Plus fluide avec une grosse bibliothèque** : l'import de Soundpad, l'ouverture et la confirmation
  de « Retirer » ne ralentissent plus avec le carré du nombre de sons. Les images se chargent
  par petits groupes au lieu de figer la fenêtre, et celles qui ne se voient plus sont libérées.
- **Le son passe avant le reste** : les sons envoyés au filtre micro et la capture d'une appli ont la
  priorité des autres flux audio, pour ne pas être coupés par un jeu qui occupe tout le processeur.
- **En ligne** : la connexion au serveur reste ouverte d'une requête à l'autre.
- **Serveur** : les sons et la liste sont sur le disque avant la réponse, et un changement qui ne peut
  pas être écrit (disque plein) est refusé en entier.

## 0.13 — 24 décembre 2026

- **La colonne de gauche devient un rail d'icônes** : elle passe de 208 à 64 pixels, une tuile par
  lieu (Tous les sons, Favoris, En ligne, Mixage), une pastille à initiale par catégorie (sa
  couleur vient de son nom, comme celle d'un son sans image), et en bas Réglages et la mise à
  jour, qui n'est plus qu'une icône avec un point turquoise (ses mots, « Mettre à jour vers… »,
  s'affichent au survol). Le nom, le nombre de sons et le raccourci s'affichent à droite de la
  tuile quand le pointeur s'y arrête, et aussi quand elle a le focus au clavier (Tab). Le profil
  est la pastille du haut : un clic ouvre la liste, avec la phrase qui dit ce qu'un profil
  retient. Le « + » sous les catégories ouvre un petit champ pour le nom. Un clic droit sur une
  catégorie donne son raccourci ou la supprime, et Suppr la supprime aussi quand elle a le focus
  (le « × » du survol n'a plus de place ; une confirmation précède toujours la suppression). Quand
  les catégories sont trop nombreuses pour la hauteur de la fenêtre, une fine barre le montre à
  droite, et Tab fait défiler jusqu'à la tuile voulue. Sur une fenêtre de 1280 pixels, la grille
  gagne deux colonnes de pads (9 au lieu de 7).
- **La liste « En cours » tient dans la colonne de 240 pixels** : la phrase « Solo : … » passe sur
  deux lignes, avec « Tout écouter » dessous, au lieu de pousser le bouton hors de la colonne ; et
  dans une carte dépliée, « Boucle » et « Garder ces réglages » sont l'un sous l'autre, car côte à
  côte ils prenaient 223 pixels pour 198 et la carte dépassait.
- **Une barre du bas plus soignée** : la pastille devient une capsule presque noire au bord
  clair, et le bouton du micro y est un grand disque (72 pixels) qui dépasse d'elle. Un micro y est
  dessiné, et deux anneaux lumineux l'entourent tant que Bruitage envoie quelque chose aux autres,
  plus vifs sous le pointeur. « M'écouter » devient un anneau turquoise quand il est allumé, le bouton d'arrêt ne
  change pas. Les infobulles, le nom lu par les lecteurs d'écran et l'anneau du clavier restent ;
  la partie du disque qui dépasse de la capsule se clique aussi.

## 0.12 — 23 décembre 2026

- **Une fenêtre plus proche de Voicemod** : gris neutres et turquoise à la place des gris bleutés et
  de l'orange (l'icône et le logo restent orange, comme les avertissements). En bas, une pastille de
  boutons ronds (tout arrêter, le grand micro qui coupe ce que les autres entendent, « M'écouter »,
  le dernier son cliqué) ; la carte « qui t'entend » devient une ligne à sa gauche. La colonne de
  droite montre le dernier son cliqué : image, titre, raccourci, volume, mode de lecture, vitesse,
  favori. La page Mixage prend toute la largeur, en trois cartes (Entrées, Sources, Sorties), avec
  des vumètres à points, des faders jaunes (ce que tu entends) ou turquoise (ce que les autres
  entendent), et le muet et la valeur sous chaque fader.
- **Une mise à jour qui se montre** : le bouton « Mettre à jour » ouvre une fenêtre qui dit ce qui
  va se passer (Bruitage se ferme et se relance, les sons en cours s'arrêtent, la bibliothèque ne
  bouge pas) avant de partir, avec « Plus tard » et un lien vers les nouveautés. Une fois lancée, elle
  montre le téléchargement (barre, pourcentage, Mo), la vérification du fichier, l'installation et
  le redémarrage. En cas d'échec, la fenêtre revient à la question et dit pourquoi. Bruitage
  cherche maintenant une nouvelle version toutes les six heures et non plus seulement au lancement,
  le dit par une notification quand sa fenêtre est rangée, et Réglages, « Mises à jour », permet de
  vérifier tout de suite. La vérification du fichier (SHA-256)
  et le remplacement de l'exe n'ont pas changé.
- **Un assistant d'installation** à la place de la boîte de dialogue : au premier lancement d'un
  exe pas encore installé, une fenêtre aux couleurs de l'appli (Bienvenue, Options, Installation,
  Terminé) propose un raccourci sur le Bureau et le lancement avec Windows, montre l'avancement
  (la tâche en cours tourne, le pourcentage s'affiche) et lance l'appli installée. Si l'installation
  échoue, le message est dans un cadre avec « Copier le détail ». Entrée passe à l'étape suivante
  quand aucun bouton n'a le focus. « Pas maintenant » ouvre Bruitage sans l'installer. Toujours
  sans droits administrateur, toujours un seul exe.
- **La carte du haut ne ment plus** : si tu retires « Autres » de la bande Sons, ou si tu coupes la
  sortie « Les autres », elle le dit (« Tes sons restent chez toi », « Les autres ne t'entendent
  pas ») avec un bouton pour revenir, au lieu de « Les autres t'entendent ».
- **Une table de mixage**, sur sa propre page (« Mixage », dans la colonne de gauche). Chaque source (les sons, ta voix, chacun des
  micros ajoutés, l'appli rejouée) a sa bande : volume, vumètre, muet, solo, et des boutons « Moi »,
  « Autres » (et « S3 », « S4 ») qui disent vers quelle sortie elle part. Rien ne change tant que tu
  n'y touches pas : les sons vont au casque et aux autres, ta voix, les micros et l'appli aux
  autres seulement. Les envois et les volumes font partie du mixage de chaque profil.
- **Le solo** isole une source dans ton casque, même si elle n'y est pas envoyée (comme l'écoute
  avant fader d'une console). Il ne touche jamais à ce que les autres entendent.
  Il n'est pas enregistré, et un solo sur une bande qui disparaît (micro retiré, appli coupée) se
  termine avec elle, pour que ton casque ne reste pas muet sans rien à l'écran pour le défaire.
- **Des sorties en plus** : jusqu'à deux, sur n'importe quelle sortie audio (enceintes, câble virtuel
  pour OBS). Chaque sortie a son volume, son muet et son vumètre, y compris le casque et les autres.
  Un appareil déjà pris par une autre sortie est refusé, et l'écran le dit. Retirer une sortie
  efface les envois qui y allaient. Une écoute (l'aperçu dans « Modifier le son », « écouter » dans la
  bibliothèque en ligne) ne va jamais aux autres ni aux sorties ajoutées, et s'entend même si la
  bande Sons n'envoie plus rien au casque.
- **Sous le capot** : chaque sortie lit sa propre copie du son de chaque source, à son propre
  rythme (les appareils n'ont pas la même horloge). Un micro ou l'appli ne sont ouverts que s'ils
  vont vers une sortie ouverte : Windows n'affiche pas le micro « en cours d'utilisation » pour rien.
  Les erreurs de flux ont chacune leur drapeau : une sortie qui tombe ne coupe plus les micros.
  Le volume de la bande Sons pour « Autres » reste celui des sons seulement : ta voix n'en dépend
  pas, comme avant.
- **Un seul endroit pour chaque réglage d'un son** : « Modifier le son » garde le titre, l'image,
  la partie jouée, les fondus, le raccourci, les catégories et le partage. Le volume, la vitesse, le
  mode de relance et le favori ne se règlent plus que dans la colonne de droite, qui montre le son
  qu'on modifie. « Annuler » ne les annule donc plus : la colonne les applique tout de suite, comme
  la table de mixage. Depuis la page Mixage, qui n'a pas de colonne de droite, « Garder 15 s »
  ouvre le clip dans l'éditeur et ramène à la bibliothèque, où la colonne montre ce clip.
- **Chaque réglage n'a plus qu'une place** : l'import de Soundpad n'est plus dans Réglages, mais
  seulement dans « Ajouter des sons » ; le bouton « Mettre à jour… » de Réglages a disparu, celui
  de la colonne de gauche reste (Réglages dit où il est) ; l'interrupteur « Réduire le bruit de ma
  voix » n'est plus sur la page Mixage, mais seulement dans Réglages, « Ma voix », avec sa force.
- **Deux restes des anciennes versions s'en vont** : le nettoyage des caches de la version Electron
  dans le dossier de données, et le refus de démarrer tant que « Soundpad Improved » tourne. Le
  dossier `soundpad-improved` est toujours déplacé vers `bruitage` quand rien ne le tient ; si
  l'ancienne appli tourne encore, Bruitage utilise son dossier, et les deux peuvent écrire la même
  bibliothèque.
- **Une bibliothèque plus récente n'est plus écrasée** : `library.json` garde la version de Bruitage
  qui l'a écrite. Une version plus ancienne (après un retour en arrière, ou un vieil exe resté
  quelque part) qui trouve une bibliothèque écrite par une version plus récente (la 0.12 devant une
  bibliothèque écrite par la 0.13) l'ouvre sans rien enregistrer, le dit au lancement et à la
  première modification, et ne supprime ni clip ni image. Seuls les deux premiers numéros comptent :
  une compilation plus ancienne de la même version écrit comme avant. Les versions déjà publiées ne connaissent pas ce garde-fou : il
  protège à partir de celle-ci.
- **Une erreur du moteur audio se dit** : si le fil qui ouvre les sorties et les micros plante, il
  ne s'arrête plus en silence avec tous les flux fermés. Bruitage ferme les flux, le dit une fois
  (« Le moteur audio a rencontré une erreur… ») et ne réessaie qu'au prochain changement d'un réglage
  audio, au lieu de retomber dans la même erreur toutes les deux secondes.

## 0.11 — 10 décembre 2026

- **Les Releases se publient sur tag** (`v0.11.0`), plus à chaque push : un nouvel exe à chaque push
  n'avait aucune réputation auprès de l'antivirus, et l'appli le proposait à tout le monde. Un push
  sur une branche compile et teste seulement. L'exe porte le numéro du tag, c'est lui que l'appli
  compare pour proposer une mise à jour.
- **Une chaîne de build plus sûre** : actions de la CI épinglées à un commit, `--locked` partout,
  Dependabot (actions et crates, sans les versions majeures), et une attestation de provenance :
  `gh attestation verify Bruitage-<version>.exe -R Augaton/bruitage` prouve que l'exe sort de la CI
  de ce dépôt.
- **Relance sans PowerShell** (mise à jour, installation, « Relancer Bruitage à part ») : l'instance
  qui ferme laisse une note, Explorateur ouvre le nouvel exe tout de suite, et celui-ci attend la
  fermeture de l'ancien (30 s au plus) avant de prendre sa place. Une note de plus d'une minute est
  ignorée : un double-clic ordinaire n'attend jamais. Le filtre micro et le retrait du dossier à la
  désinstallation gardent PowerShell.
- **Des fondus** : « Tout arrêter » descend en 0,3 s au lieu de couper net (un son en pause ou en
  boucle disparaît aussi). Chaque son a un fondu d'entrée et un fondu de sortie, jusqu'à 5 s, dans
  « Modifier le son » ; ils comptent dans l'aperçu et dans le son partagé. Une boucle ne monte qu'à
  son premier tour et ne s'estompe pas : le fondu de sortie ne joue que si le son se termine.

- **Des profils** : un par jeu ou par soirée, en haut de la colonne de gauche (« Nouveau profil… »).
  Il part du mixage actuel (volumes, micros ajoutés, réduction de bruit, baisse automatique) et peut
  mettre des catégories de côté : elles disparaissent de la liste, avec leurs sons (sauf ceux d'une
  catégorie affichée) et leurs raccourcis, qui ne sont plus pris. Changer de profil charge son
  mixage ; le profil quitté garde le sien. Le raccourci « Passer au profil suivant » (Réglages)
  le fait en jeu, avec un bip. « Par défaut » est la bibliothèque d'avant, qui affiche tout ; le
  dernier profil supprimé le fait disparaître. Les sons sans catégorie et les catégories créées
  ensuite restent affichés dans tous les profils. Des micros coupés le restent d'un profil à l'autre.

## 0.10 — 8 décembre 2026

- **Moins anonyme pour Windows** : l'exe porte maintenant son nom, sa version, son éditeur, son icône et
  un manifeste (Détails des propriétés, Gestionnaire des tâches). Windows Defender le prend encore
  parfois pour un cheval de Troie (`Trojan:Win32/…!ml`, une détection automatique d'un fichier neuf
  et non signé : un faux positif) ; la FAQ dit comment vérifier le fichier (la somme SHA-256 est
  maintenant dans les notes de chaque Release) et le récupérer.
- **Mise à jour : si un antivirus retire le nouvel exe juste après son écriture**, l'ancien revient
  et Bruitage reste ouvert avec un message, au lieu de se fermer sur rien.
- **Une fenêtre plus simple**, déjà publiée dans la 0.9.27 : à gauche, où sont les sons ; au centre, les tuiles, plus grandes, avec
  leur image, leur raccourci et leur étoile ; à droite, qui t'entend (« Les autres t'entendent » ou
  « Toi seul entends les sons », avec le bouton qui règle le problème), les sons en cours, les
  volumes, la réduction de bruit et l'appli rejouée. La barre du bas et le bandeau des sons en cours
  disparaissent.
- **Réglages sur une seule page**, du plus important au moins important, au lieu de cinq onglets :
  l'envoi aux autres se choisit sur trois cartes (le filtre, un câble virtuel, ton casque seul), la
  force de la réduction de bruit sur trois boutons, et les options rares sont repliées.
- **Choisir une appli à rejouer la rejoue aussitôt**, sans second clic.
- **Premier lancement** : une bibliothèque vide propose d'ajouter des sons, puis, tant que l'envoi aux
  autres n'est pas réglé, de le régler.
- **Un câble virtuel d'une autre marque** se choisit dans la liste des sorties ; rien n'est enregistré
  tant qu'aucune n'est choisie.
- **Un câble réglé mais introuvable** est dit comme tel (« Le câble X est introuvable : est-il
  branché, ou installé ? »), au lieu de « Aucun envoi n'est réglé ».
- **Une ligne de réglage répond au clic sur toute sa largeur**, pas seulement sur son interrupteur.
- **L'appli qui a lancé Bruitage n'a plus l'air d'avoir disparu** : lancé depuis le navigateur qui
  l'a téléchargé, Bruitage était absent de la liste de ce navigateur (le rejouer reprendrait aussi le
  son de Bruitage). Sa tuile est maintenant grisée, avec une explication et un bouton « Relancer
  Bruitage à part », qui le rouvre depuis l'Explorateur.
- **Un message ne cache plus « Fermer »** : tant qu'une fenêtre est ouverte, il passe en bas à gauche.
- **Installation** : au premier lancement, Bruitage propose de s'installer (une seule fois ; ensuite,
  Réglages, « Installer… »). Il se copie dans `%LOCALAPPDATA%\Programs\Bruitage`, ajoute un raccourci
  au menu Démarrer et une entrée dans « Applications installées », puis se relance depuis là. Sans
  droits administrateur, et sans second fichier à publier : c'est le même exe. Le nom fixe
  `Bruitage.exe` fait que les mises à jour remplacent le programme sur place. Le fichier téléchargé
  n'est pas touché. « Lancer avec Windows » reste sur l'exe installé, même si tu relances un exe
  téléchargé.
- **Désinstallation** : « Applications installées », « Désinstaller » (ou `Bruitage.exe --uninstall`)
  retire le programme, le raccourci, le lancement avec Windows et l'entrée de la liste. Elle propose
  de retirer le filtre micro s'il est installé, et ne supprime ta bibliothèque et tes réglages que si
  tu le demandes (non par défaut).
- **Mise à jour depuis l'appli** : « Mettre à jour vers X » installe la nouvelle version au lieu
  d'ouvrir la page de téléchargement. Bruitage télécharge l'exe de la Release, vérifie sa taille et
  sa somme SHA-256 (celle que GitHub publie pour le fichier), puis se ferme et se relance. Une
  version dont la somme manque n'est jamais installée : le bouton ouvre alors la page. L'exe écrit
  par l'appli n'est pas marqué « téléchargé » : Windows ne redemande plus SmartScreen. L'ancien exe n'est
  jamais supprimé avant que le nouveau ait démarré. Un exe nommé `Bruitage-0.10.28.exe` voit arriver
  `Bruitage-0.10.29.exe` à côté de lui ; l'ancien fichier reste, à supprimer toi-même.
- **Plusieurs micros** : « Ajouter un micro… », dans la colonne de droite, mélange jusqu'à quatre
  autres micros (un invité, un instrument) à ce que les autres entendent, comme les entrées d'une
  table de mixage. Chacun a son volume, son bouton pour le couper et son niveau, et baisse les sons
  quand il parle, comme ta voix. Ils passent bruts ; un interrupteur « Réduire le bruit » par micro
  les nettoie comme une voix (à éviter sur un instrument : il serait coupé aussi). Avec le filtre, un
  micro qui l'a n'est pas proposé (il rebouclerait les sons) ; avec un câble virtuel, ton micro
  principal non plus (il est déjà mélangé). Un micro débranché se rouvre dès qu'il revient.
- **Ta voix a sa bande, avec un bouton pour la couper**, avec un câble virtuel : volume (il quitte
  « Volume des sons »), niveau et coupure, comme les micros ajoutés. Avec le filtre, ta voix est le
  micro de Windows : Bruitage ne peut pas la couper.
- **Un raccourci « Couper / reprendre mes micros »** (Réglages) coupe d'un coup tous les micros ajoutés
  et, avec un câble virtuel, ta voix ; il les rend s'ils étaient tous coupés. Un bip le confirme au
  casque. Avec le filtre, ta voix est le micro de Windows : le raccourci ne coupe que les micros
  ajoutés, et le dit par un message au lieu du bip (ta voix passe toujours). Sans rien à couper, il
  le dit aussi. Un micro coupé le reste au lancement suivant, avec un message pour le rappeler.
- **Le choix d'une appli à rejouer, plus lisible** : Teams, Edge, OBS Studio et VLC portent leur vrai
  nom, Steam et son processus de son ne font plus qu'une tuile (c'est le processus de son qui est
  capté, pas les jeux que Steam a lancés), et les titres de fenêtre perdent les
  caractères que la police ne sait pas dessiner (marques invisibles, icônes parasites, cases vides).
- **Les restes de la version Electron disparaissent** du dossier de données (`Cache`, `GPUCache`,
  `Local Storage`, `Network`, `Preferences`… : une liste de noms précise, rien d'autre) au premier
  lancement. Ta bibliothèque, tes sons et leur cache restent.

## 0.9 — 7 décembre 2026

- **« Partager » n'envoie que la partie jouée** d'un son découpé.
- **Partager plusieurs sons d'un coup** : sélectionne-les, puis « Partager » ; une confirmation est demandée.
- **Toutes les applis ouvertes** sont proposées à rejouer, même celles qui n'ont encore rien joué : la
  capture démarre alors à leur premier son.
- Corrigé : une sortie audio récalcitrante pouvait vider la liste des applis.
- **Choisir l'appli sur des tuiles**, comme le partage d'écran de Discord : l'icône, le nom et le
  titre d'une fenêtre de chaque appli, celle qui est choisie entourée. Son icône reste dans la barre
  du bas.
- **Réduction de bruit sur tous les micros avec le filtre** : elle ne marchait qu'avec un micro réglé
  sur 48 000 Hz dans Windows (44 100 Hz et 16 000 Hz sont courants). Le filtre micro est à mettre à
  jour une fois.

## 0.8 — 7 décembre 2026

- **Nouvelle disposition** : les sons en tuiles (six colonnes dans la plus petite fenêtre), la
  colonne de droite remplacée par la barre du bas, les sons en cours en bandeau.
- **Découpe sur la forme d'onde**, avec relance automatique à chaque poignée lâchée.
- **« Garder 15 s »** : les dernières secondes de l'appli rejouée deviennent un son.
- **Réglages en onglets**, et la réduction de bruit s'active d'un clic depuis la barre du bas.
- L'aperçu de « Modifier le son » ne s'entend plus que dans ton casque, et ne compte plus comme une
  lecture.
- Corrigé : enregistrer un son importé de Soundpad et jamais joué pouvait en couper la fin.
- Corrigé : l'aperçu au casque et le son diffusé aux autres ne s'arrêtent plus l'un l'autre.
- Corrigé : au clavier, les flèches restent sur la poignée ou le curseur choisi.
- « Garder 15 s » garde les silences de l'appli, au lieu de recoller des passages éloignés.
- Retirer un clip de « Garder 15 s » efface aussi son fichier (après confirmation).

## 0.7 — 7 décembre 2026

- **« M'écouter »** (barre du bas) : entends au casque ce que les autres reçoivent, ta voix traitée
  et les sons compris.
- **Force de la réduction de bruit** : douce, moyenne ou forte (celle de la 0.6, par défaut).
  Le filtre micro est à mettre à jour une fois.
- **Un bip dans ton casque** quand le raccourci coupe ou reprend l'appli rejouée.

## 0.6 — 7 décembre 2026

- **Réduction de bruit avec le filtre micro** : seule ta voix passe (ventilateur, clavier et
  souffle sont coupés), et les sons restent intacts. Plus besoin de celle de Discord. Il faut mettre le filtre à jour une
  fois (Réglages, « Mettre à jour le filtre »).
- **Baisse automatique** : les sons et l'appli rejouée s'effacent pendant que tu parles.
- **Découpe des sons** : début et fin réglables dans « Modifier le son », sans toucher au fichier.
- **Raccourci pour couper ou reprendre l'appli rejouée**.
- **« Tout ajouter »** dans la bibliothèque en ligne.
- Serveur : README corrigé (port 8090, accès réservé au proxy).

## 0.5 — 7 décembre 2026

- **Nouvelle disposition** : volumes, niveau envoyé et « Tout arrêter » dans une barre en bas.
- **Images des sons** : celle de Voicemod Tuna est reprise à l'import, ou choisis la tienne. Sans
  image, un carré de couleur avec l'initiale.
- **Bibliothèque entre amis** : un serveur à héberger ([server/](server/README.md), egg Pelican
  fourni), sur invitation. Écouter au casque, ajouter, partager.
- **Rejouer une appli dans le micro** (YouTube, un lecteur, un jeu…) : choisis-la dans la colonne
  de droite, avec son propre volume. « Tout arrêter » la coupe aussi. Windows 10 2004 ou plus récent.
- Durcissement : images et sons reçus décodés avec des limites, place du serveur comptée images
  comprises.

## 0.4 — 30 octobre 2026

- **Nouveau nom : Bruitage.** Au premier lancement, la bibliothèque passe de
  `%APPDATA%\soundpad-improved` à `%APPDATA%\bruitage`, avec les sons téléchargés, et le lancement
  avec Windows suit. Si Soundpad Improved est encore ouvert, Bruitage demande de le quitter d'abord.
- Le filtre micro garde ses noms internes : un filtre déjà installé continue de marcher.
- Licence MIT, README complet, guide de contribution.
- Interface plus nette : « Tout arrêter » n'est rouge que si un son joue, le curseur « Ta voix »
  disparaît avec le filtre (il n'agissait pas), chevron fin dans les listes, raccourci de recherche
  en pastille, grille alignée sur la colonne des catégories et marges égales de chaque côté.
- Sécurité du filtre micro : le PowerShell administrateur ne charge plus de modules que depuis
  System32 (un module déposé dans Documents\WindowsPowerShell\Modules pouvait remplacer une de ses
  commandes), et il n'écrit plus son résultat dans le dossier temporaire de l'utilisateur, où un
  lien aurait pu détourner cette écriture vers un fichier système.
- La fenêtre ne se redessine plus en continu pour un souffle de micro trop faible pour l'indicateur
  de niveau, ni pour des sons en pause.

## 0.3 — 30 octobre 2026

- Zone de notification : fermer la fenêtre la range, les raccourcis restent actifs. Lancement avec
  Windows.
- Un raccourci par catégorie joue un de ses sons au hasard.
- Sélection de plusieurs sons, et déplacement d'un son en le glissant.
- Sons introuvables retrouvés dans un dossier.
- Opus pris en charge (libopus), dont les messages vocaux de Discord.
- Le silence au début des sons est coupé : ils partent dès la touche.
- Une nouvelle version publiée est signalée dans la fenêtre.
- `library.json.bak` garde la bibliothèque telle qu'au lancement.
- Optimisations : rien n'est dessiné fenêtre cachée ; le survol ne décode que le son où le pointeur
  s'arrête ; un raccourci de catégorie ne décode d'avance que son prochain son ; la fin d'une voix
  ne fait plus attendre la sortie audio.
- CI : mise en forme et clippy vérifiés.

## 0.2 — 29 octobre 2026

- Réécriture en Rust : un seul exe d'environ 13 Mo, fenêtre en une demi-seconde, filtre micro
  embarqué.
- Sons depuis un lien : Voicemod Tuna, MyInstants, ou un fichier audio en ligne.
- Copier-coller rétabli, barre de titre toujours sombre.

## 0.1 — 22 octobre 2026

- Première version, en Electron : soundboard polyphonique, filtre micro Windows, import de Soundpad,
  Release publiée par la CI.
