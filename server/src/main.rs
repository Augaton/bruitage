// The shared sound library: friends with an invitation code list, send and fetch sounds.
// One JSON index and a folder of files; codes are managed from the console (Pelican's).
// Speaks plain HTTP: HTTPS is the reverse proxy's job (see README.md).
mod store;

use std::io::BufRead;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{delete, get, put};
use serde::Deserialize;
use tokio_util::io::ReaderStream;

use store::{Error, Store};

const MAX_IMAGE_BYTES: usize = 512 * 1024;
const CHUNK_BYTES: usize = 64 * 1024;

type Shared = Arc<Store>;

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match self {
            Error::Unauthorized => StatusCode::UNAUTHORIZED,
            // No place left is not 413: the app takes that one for a sound that is too long.
            Error::Forbidden | Error::Full | Error::Quota => StatusCode::FORBIDDEN,
            Error::NotFound => StatusCode::NOT_FOUND,
            Error::Duplicate => StatusCode::CONFLICT,
            Error::TooBig => StatusCode::PAYLOAD_TOO_LARGE,
            Error::Format => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Error::Disk(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        if let Error::Disk(e) = &self {
            eprintln!("[disque] {e}");
        }
        (status, self.message()).into_response()
    }
}

/// The friend behind the request. Checked before the body is read.
struct User(String);

impl FromRequestParts<Shared> for User {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, store: &Shared) -> Result<User, Error> {
        parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .and_then(|code| store.user(code.trim()))
            .map(User)
            .ok_or(Error::Unauthorized)
    }
}

#[derive(Deserialize)]
struct Search {
    #[serde(default)]
    q: String,
}

#[derive(Deserialize)]
struct Upload {
    title: String,
}

/// Hashing and writing a file would hold up every other request.
async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|e| Error::Disk(e.to_string()))?
}

/// A file a friend sent: never to be taken for anything but what it is said to be.
async fn file(kind: &'static str, path: PathBuf) -> Result<Response, Error> {
    let file = tokio::fs::File::open(path)
        .await
        .map_err(Error::missing_or_disk)?;
    let size = file.metadata().await.map_err(Error::disk)?.len();
    let headers = [
        (header::CONTENT_TYPE, kind.to_string()),
        (header::CONTENT_LENGTH, size.to_string()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
    ];
    let body = Body::from_stream(ReaderStream::with_capacity(file, CHUNK_BYTES));
    Ok((headers, body).into_response())
}

async fn list(State(s): State<Shared>, User(me): User, Query(search): Query<Search>) -> Response {
    Json(s.list(&me, &search.q)).into_response()
}

async fn upload(
    State(s): State<Shared>,
    User(me): User,
    Query(up): Query<Upload>,
    body: Bytes,
) -> Result<String, Error> {
    blocking(move || s.add(&me, &up.title, &body)).await
}

async fn set_image(
    State(s): State<Shared>,
    User(me): User,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<(), Error> {
    blocking(move || s.set_image(&me, &id, &body)).await
}

async fn audio(
    State(s): State<Shared>,
    _: User,
    Path(id): Path<String>,
) -> Result<Response, Error> {
    let (path, ext) = s.audio(&id)?;
    file(store::content_type(&ext), path).await
}

async fn image(
    State(s): State<Shared>,
    _: User,
    Path(id): Path<String>,
) -> Result<Response, Error> {
    let path = s.image(&id)?;
    file("image/png", path).await
}

async fn remove(
    State(s): State<Shared>,
    User(me): User,
    Path(id): Path<String>,
) -> Result<(), Error> {
    blocking(move || s.remove(&id, Some(&me))).await
}

fn app(store: Shared, max_upload: usize) -> Router {
    Router::new()
        .route("/api/sounds", get(list).post(upload))
        .route("/api/sounds/{id}", delete(remove))
        .route("/api/sounds/{id}/audio", get(audio))
        .route(
            "/api/sounds/{id}/image",
            put(set_image)
                .get(image)
                .layer(DefaultBodyLimit::max(MAX_IMAGE_BYTES)),
        )
        .layer(DefaultBodyLimit::max(max_upload))
        .with_state(store)
}

const HELP: &str = "Commandes : invite <nom> · revoke <nom> · users · list · remove <id> · stop";

/// What `invite` prints: with the public address, one text to send as it is.
fn invitation(public_url: &str, name: &str, code: &str) -> String {
    let url = public_url.trim().trim_end_matches('/');
    if url.is_empty() {
        format!(
            "Code de {name} (affiché une seule fois) : {code}\nÀ envoyer sous la forme https://ton-adresse#{code}"
        )
    } else {
        format!("Invitation de {name} (affichée une seule fois) : {url}#{code}")
    }
}

/// One console line. Returns false to stop the server.
fn command(store: &Shared, public_url: &str, line: &str) -> bool {
    let line = line.trim();
    let (verb, arg) = line.split_once(' ').unwrap_or((line, ""));
    let arg = arg.trim();
    match verb {
        "" => {}
        "stop" => return false,
        "invite" if !arg.is_empty() => match store.invite(arg) {
            Ok(code) => println!("{}", invitation(public_url, arg, &code)),
            Err(e) => println!("Impossible : {}", e.message()),
        },
        "revoke" if !arg.is_empty() => match store.revoke(arg) {
            Ok(()) => println!("{arg} n'a plus accès. Ses sons restent."),
            Err(e) => println!("Impossible : {}", e.message()),
        },
        "users" => {
            for u in store.users() {
                println!("{u}  ({} Mo)", store.used(Some(&u)).div_ceil(1024 * 1024));
            }
        }
        "list" => {
            for x in store.list("", "") {
                println!("{}  {}  ({})", x.id, x.title, x.author);
            }
        }
        "remove" if !arg.is_empty() => match store.remove(arg, None) {
            Ok(()) => println!("Son retiré."),
            Err(e) => println!("Impossible : {}", e.message()),
        },
        _ => println!("{HELP}"),
    }
    true
}

fn env_or<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let max_upload = env_or("MAX_UPLOAD_MB", 10usize) * 1024 * 1024;
    let max_storage = env_or("MAX_STORAGE_MB", 2048u64) * 1024 * 1024;
    let max_friend = env_or("MAX_FRIEND_MB", 512u64) * 1024 * 1024;
    let dir: String = env_or("DATA_DIR", "data".into());
    let store = Arc::new(Store::open(
        dir.into(),
        max_upload,
        max_storage,
        max_friend,
    )?);
    let ip = env_or("BIND_IP", std::net::IpAddr::from([0, 0, 0, 0]));
    let address = SocketAddr::new(ip, env_or("SERVER_PORT", 8080));
    let listener = tokio::net::TcpListener::bind(address).await?;
    println!("Bruitage prêt sur {address}");
    println!("{HELP}");
    if store.users().is_empty() {
        println!("Personne n'a encore de code : tape « invite <ton nom> ».");
    }

    let (quit, mut quitting) = tokio::sync::mpsc::channel::<()>(1);
    let console = store.clone();
    let public_url: String = env_or("PUBLIC_URL", String::new());
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if !command(&console, &public_url, &line) {
                let _ = quit.blocking_send(());
                return;
            }
        }
        // No console (input closed): keep serving.
        std::mem::forget(quit);
    });
    axum::serve(listener, app(store, max_upload))
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = quitting.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_file_is_sent_whole_with_its_size() {
        let path =
            std::env::temp_dir().join(format!("bruitage-server-send-{}", std::process::id()));
        let bytes: Vec<u8> = (0..3 * CHUNK_BYTES + 7).map(|i| i as u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        let response = file("audio/ogg", path.clone()).await.unwrap();
        assert_eq!(
            response.headers()[header::CONTENT_LENGTH],
            bytes.len().to_string()
        );
        assert_eq!(
            response.headers()[header::X_CONTENT_TYPE_OPTIONS],
            "nosniff"
        );
        let sent = axum::body::to_bytes(response.into_body(), usize::MAX).await;
        assert_eq!(sent.unwrap(), bytes);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(file("audio/ogg", path).await.unwrap_err(), Error::NotFound);
    }

    #[test]
    fn an_invitation_is_one_text() {
        assert!(invitation(" https://s.fr/ ", "Léa", "ab12").ends_with(": https://s.fr#ab12"));
        assert!(invitation("", "Léa", "ab12").contains("Code de Léa"));
    }
}
