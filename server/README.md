# Bruitage Server

La bibliothèque de sons partagée entre amis. Chacun a un code d'invitation ; sans code, rien n'est
visible. Les sons et la liste sont des fichiers dans `data/` : sauvegarder ce dossier suffit.

## Installer sur Pelican

1. Administration, Eggs, « Importer » : `egg-bruitage-server.yaml`.
2. Créer une allocation : IP `127.0.0.1`, port `8090` (Wings occupe déjà le 8080). Puis créer un
   serveur avec cet egg et cette allocation. Wings la place sur son réseau interne : le port n'est
   pas joignable de l'extérieur.
3. L'installation vérifie la somme SHA-256 publiée par GitHub. Si elle a échoué, envoyer `bruitage-server` (Linux
   x86_64) à la racine avec le gestionnaire de fichiers.
4. Mettre dans « Adresse publique » l'adresse HTTPS du serveur (voir plus bas).
5. Démarrer, puis taper dans la console `invite <nom>` pour chaque ami, toi compris. La console
   affiche une invitation `https://sons.exemple.fr#code`, une seule fois : envoie-la telle quelle.

## HTTPS, obligatoire

Le serveur parle HTTP ; l'appli n'accepte que HTTPS, pour que les codes ne circulent pas en clair.
Place un proxy devant le port du serveur, avec un nom de domaine qui pointe vers la machine.

L'adresse à lui donner est celle que `docker ps` affiche devant `->8090/tcp` (souvent
`172.18.0.1:8090` avec Pelican ; `127.0.0.1:8090` sans Pelican).

Avec Caddy :

```
sons.exemple.fr {
    reverse_proxy 172.18.0.1:8090
}
```

Avec Nginx, dans `/etc/nginx/sites-available/bruitage.conf` :

```
server {
    listen 80;
    server_name sons.exemple.fr;

    location / {
        proxy_pass http://172.18.0.1:8090;
        client_max_body_size 50m;
    }
}
```

Puis activer le site et demander le certificat :

```
sudo ln -s /etc/nginx/sites-available/bruitage.conf /etc/nginx/sites-enabled/
sudo nginx -t && sudo systemctl reload nginx
sudo certbot --nginx -d sons.exemple.fr
```

Sans Pelican, lance le serveur avec `BIND_IP=127.0.0.1` : seul le proxy y accède. Ne compte pas sur
`ufw` pour fermer un port publié par Docker, Docker passe devant.

Les invitations restent dans l'historique de la console : qui a accès à la console du serveur peut
les lire. `revoke` puis `invite` en refait une.

Dans Bruitage : « En ligne », coller l'invitation, « Se connecter ».

## Console

| Commande | Effet |
|---|---|
| `invite <nom>` | Crée une invitation pour un ami |
| `revoke <nom>` | Retire son accès (ses sons restent) |
| `users` | Qui a un code, et la place que prennent ses sons |
| `list` | Les sons, avec leur identifiant |
| `remove <id>` | Retire un son |
| `stop` | Arrête le serveur |

## Réglages (variables d'environnement)

`SERVER_PORT` (8080), `BIND_IP` (0.0.0.0), `DATA_DIR` (`data`), `MAX_UPLOAD_MB` (10),
`MAX_STORAGE_MB` (2048), `MAX_FRIEND_MB` (512), `PUBLIC_URL` (vide).

`MAX_FRIEND_MB` est la place qu'un ami peut prendre à lui seul, images comprises : au-delà, il doit
retirer un de ses sons pour en envoyer un autre. Ce qu'il avait déjà envoyé reste. Elle ne protège les
autres que si `MAX_STORAGE_MB` est plus grand : avec la même valeur pour les deux, un seul ami peut tout
prendre.

## Compiler

```
cargo build --release --target x86_64-unknown-linux-musl
cargo test
```

Tu es responsable de ce que ton serveur distribue : ne partagez que des sons que vous avez le droit
de partager.
