# Bruitage Server

La bibliothèque de sons partagée entre amis. Chacun a un code d'invitation ; sans code, rien n'est
visible. Les sons et la liste sont des fichiers dans `data/` : sauvegarder ce dossier suffit.

## Installer sur Pelican

1. Administration, Eggs, « Importer » : `egg-bruitage-server.yaml`.
2. Créer un serveur avec cet egg et une allocation (un port).
3. Si le téléchargement du programme a échoué à l'installation, envoyer `bruitage-server` (Linux
   x86_64) à la racine avec le gestionnaire de fichiers.
4. Mettre dans « Adresse publique » l'adresse HTTPS du serveur (voir plus bas).
5. Démarrer, puis taper dans la console `invite <nom>` pour chaque ami, toi compris. La console
   affiche une invitation `https://sons.exemple.fr#code`, une seule fois : envoie-la telle quelle.

## HTTPS, obligatoire

Le serveur parle HTTP ; l'appli n'accepte que HTTPS, pour que les codes ne circulent pas en clair.
Place un proxy devant le port du serveur, avec un nom de domaine. Avec Caddy :

```
sons.exemple.fr {
    reverse_proxy 127.0.0.1:8080
}
```

Avec Nginx (déjà là si le panel s'en sert), dans un `server` en HTTPS :

```
location / {
    proxy_pass http://127.0.0.1:8080;
    client_max_body_size 50m;
}
```

Les invitations restent dans l'historique de la console : qui a accès à la console du serveur peut
les lire. `revoke` puis `invite` en refait une.

Ferme ensuite le port du serveur à l'extérieur (pare-feu), pour que seul le proxy y accède.

Dans Bruitage : « En ligne », coller l'invitation, « Se connecter ».

## Console

| Commande | Effet |
|---|---|
| `invite <nom>` | Crée une invitation pour un ami |
| `revoke <nom>` | Retire son accès (ses sons restent) |
| `users` | Qui a un code |
| `list` | Les sons, avec leur identifiant |
| `remove <id>` | Retire un son |
| `stop` | Arrête le serveur |

## Réglages (variables d'environnement)

`SERVER_PORT` (8080), `BIND_IP` (0.0.0.0), `DATA_DIR` (`data`), `MAX_UPLOAD_MB` (10),
`MAX_STORAGE_MB` (2048), `PUBLIC_URL` (vide).

## Compiler

```
cargo build --release --target x86_64-unknown-linux-musl
cargo test
```

Tu es responsable de ce que ton serveur distribue : ne partagez que des sons que vous avez le droit
de partager.
