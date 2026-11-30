//! Smart-HTTP git transport: `info/refs`, `git-upload-pack`, `git-receive-pack`.

use std::{collections::HashMap, io};

use axum::{
    Router,
    body::{Body, Bytes},
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::TryStreamExt;
use gg_backend::{BoxRead, Service, diff_refs};
use gg_store::{Repository, Role, User};
use tokio::io::AsyncReadExt;
use tokio_util::io::StreamReader;

use crate::{auth, state::AppState};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/{project}/{repo}/info/refs", get(info_refs))
        .route("/{project}/{repo}/git-upload-pack", post(upload_pack))
        .route("/{project}/{repo}/git-receive-pack", post(receive_pack))
}

fn plain(status: StatusCode, msg: &str) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        format!("{msg}\n"),
    )
        .into_response()
}

fn challenge() -> Response {
    let mut r = plain(StatusCode::UNAUTHORIZED, "authentication required");
    r.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_static("Basic realm=\"gamegit\""),
    );
    r
}

fn internal(e: impl std::fmt::Display) -> Response {
    tracing::error!("git http: {e}");
    plain(StatusCode::INTERNAL_SERVER_ERROR, "internal server error")
}

/// Authenticate and authorize a git request. Unauthenticated requests always get 401 (even for
/// unknown repositories); authenticated users without access to the project get 404.
#[allow(
    clippy::result_large_err,
    reason = "the error is the HTTP response itself, returned once per request"
)]
async fn authorize(
    st: &AppState,
    headers: &HeaderMap,
    project: &str,
    repo_git: &str,
    svc: Service,
) -> Result<(Repository, User), Response> {
    let Some((username, secret)) = auth::parse_basic(headers) else {
        return Err(challenge());
    };
    let user = match auth::check_basic(st, &username, &secret).await {
        Ok(Some(u)) => u,
        Ok(None) => return Err(challenge()),
        Err(e) => return Err(internal(e.message)),
    };
    let not_found = || plain(StatusCode::NOT_FOUND, "repository not found");
    let Some(repo_name) = repo_git.strip_suffix(".git") else {
        return Err(not_found());
    };
    let project = match st.store.project_by_slug(project).await {
        Ok(Some(p)) => p,
        Ok(None) => return Err(not_found()),
        Err(e) => return Err(internal(e)),
    };
    let repo = match st.store.repo_by_name(project.id, repo_name).await {
        Ok(Some(r)) => r,
        Ok(None) => return Err(not_found()),
        Err(e) => return Err(internal(e)),
    };
    let role = if user.is_admin {
        Some(Role::Owner)
    } else {
        st.store
            .member_role(project.id, user.id)
            .await
            .map_err(internal)?
    };
    // Public repositories can be fetched by every signed-in user; pushing stays members-only.
    let role = match role {
        Some(r) => r,
        None if repo.is_public() => Role::Guest,
        None => return Err(not_found()),
    };
    let needed = match svc {
        Service::UploadPack if repo.is_public() => Role::Guest,
        Service::UploadPack => Role::Reporter,
        Service::ReceivePack => Role::Developer,
    };
    if role < needed {
        return Err(plain(
            StatusCode::FORBIDDEN,
            "you do not have permission for this operation",
        ));
    }
    Ok((repo, user))
}

fn protocol(headers: &HeaderMap) -> Option<String> {
    headers
        .get("git-protocol")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

fn is_v2(proto: Option<&str>) -> bool {
    proto.is_some_and(|p| p.split(':').any(|kv| kv.trim() == "version=2"))
}

fn pkt_line(s: &str) -> Vec<u8> {
    let mut v = format!("{:04x}", s.len() + 4).into_bytes();
    v.extend_from_slice(s.as_bytes());
    v
}

async fn info_refs(
    State(st): State<AppState>,
    Path((project, repo)): Path<(String, String)>,
    Query(q): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let svc = match q.get("service").map(String::as_str) {
        Some("git-upload-pack") => Service::UploadPack,
        Some("git-receive-pack") => Service::ReceivePack,
        _ => return plain(StatusCode::FORBIDDEN, "dumb HTTP protocol is not supported"),
    };
    let (repo, _user) = match authorize(&st, &headers, &project, &repo, svc).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let proto = protocol(&headers);
    let adv = match st
        .git
        .advertise(&st.repo_dir(repo.id), svc, proto.as_deref())
        .await
    {
        Ok(a) => a,
        Err(e) => return internal(e),
    };
    let mut body = Vec::with_capacity(adv.len() + 40);
    if !is_v2(proto.as_deref()) {
        body.extend(pkt_line(&format!("# service={}\n", svc.name())));
        body.extend_from_slice(b"0000");
    }
    body.extend(adv);
    (
        [
            (
                header::CONTENT_TYPE,
                format!("application/x-{}-advertisement", svc.name()),
            ),
            (header::CACHE_CONTROL, "no-cache".to_string()),
        ],
        body,
    )
        .into_response()
}

async fn upload_pack(
    st: State<AppState>,
    p: Path<(String, String)>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    rpc(st, p, headers, body, Service::UploadPack).await
}

async fn receive_pack(
    st: State<AppState>,
    p: Path<(String, String)>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    rpc(st, p, headers, body, Service::ReceivePack).await
}

async fn rpc(
    State(st): State<AppState>,
    Path((project, repo)): Path<(String, String)>,
    headers: HeaderMap,
    body: Body,
    svc: Service,
) -> Response {
    let (repo, user) = match authorize(&st, &headers, &project, &repo, svc).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let dir = st.repo_dir(repo.id);
    let push_guard = if svc == Service::ReceivePack {
        Some(st.push_lock(repo.id).lock_owned().await)
    } else {
        None
    };
    let before = if svc == Service::ReceivePack {
        match st.git.list_refs(&dir).await {
            Ok(r) => Some(r),
            Err(e) => return internal(e),
        }
    } else {
        None
    };

    let reader = StreamReader::new(body.into_data_stream().map_err(io::Error::other));
    let gzip = headers
        .get(header::CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("gzip") || v.eq_ignore_ascii_case("x-gzip"));
    let input: BoxRead = if gzip {
        Box::pin(async_compression::tokio::bufread::GzipDecoder::new(
            tokio::io::BufReader::new(reader),
        ))
    } else {
        Box::pin(reader)
    };

    let proto = protocol(&headers);
    let mut out = match st.git.serve(&dir, svc, proto.as_deref(), input).await {
        Ok(o) => o,
        Err(e) => return internal(e),
    };

    // Forward the response as it is produced.
    let (tx, rx) = tokio::sync::mpsc::channel::<io::Result<Bytes>>(8);
    tokio::spawn(async move {
        let mut buf = vec![0u8; 64 * 1024];
        let mut client_gone = false;
        loop {
            match out.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    if !client_gone
                        && tx
                            .send(Ok(Bytes::copy_from_slice(&buf[..n])))
                            .await
                            .is_err()
                    {
                        // Client went away: keep draining so git finishes before refs are compared.
                        client_gone = true;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e)).await;
                    break;
                }
            }
        }
        // Record ref changes before closing the response, so a finished push is fully recorded.
        if let Some(before) = before {
            match st.git.list_refs(&dir).await {
                Ok(after) => {
                    let updates = diff_refs(&before, &after);
                    if !updates.is_empty() {
                        if let Err(e) = st.store.log_ref_updates(repo.id, user.id, &updates).await {
                            tracing::error!("logging ref updates: {e}");
                        }
                        crate::mr::on_push_repo(&st, &repo, &updates, &user).await;
                    }
                }
                Err(e) => tracing::error!("listing refs after push: {e}"),
            }
        }
        drop(tx);
        drop(push_guard);
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });
    (
        [
            (
                header::CONTENT_TYPE,
                format!("application/x-{}-result", svc.name()),
            ),
            (header::CACHE_CONTROL, "no-cache".to_string()),
        ],
        Body::from_stream(stream),
    )
        .into_response()
}
