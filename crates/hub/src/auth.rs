//! Single administrator for the standalone dashboard. Only the password verifier
//! survives a restart. A first-run code is delivered through the private data dir.
use crate::{AppState, storage::Storage};
use axum::{
    Json,
    body::Body,
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::StreamExt;
use ring::{
    pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::{HashMap, VecDeque},
    fs::{self, OpenOptions},
    io::Write,
    num::NonZeroU32,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

const TTL: Duration = Duration::from_secs(12 * 3600);
const COOKIE: &str = "lumen_session";
const LIMIT: usize = 8;
const ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();

fn random<const N: usize>() -> anyhow::Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| anyhow::anyhow!("OS randomness unavailable"))?;
    Ok(bytes)
}

struct Verifier {
    salt: [u8; 16],
    hash: [u8; 32],
    rounds: NonZeroU32,
}

impl Verifier {
    fn new(password: &str) -> anyhow::Result<Self> {
        let salt = random()?;
        let mut hash = [0; 32];
        pbkdf2::derive(
            pbkdf2::PBKDF2_HMAC_SHA256,
            ROUNDS,
            &salt,
            password.as_bytes(),
            &mut hash,
        );
        Ok(Self {
            salt,
            hash,
            rounds: ROUNDS,
        })
    }

    fn matches(&self, password: &str) -> bool {
        pbkdf2::verify(
            pbkdf2::PBKDF2_HMAC_SHA256,
            self.rounds,
            &self.salt,
            password.as_bytes(),
            &self.hash,
        )
        .is_ok()
    }
}

#[derive(Clone)]
struct Session {
    expires: Instant,
    revoked: CancellationToken,
}

impl Session {
    async fn ended(self) {
        tokio::select! {
            _ = self.revoked.cancelled() => {},
            _ = tokio::time::sleep_until(self.expires) => {},
        }
    }
}

struct Credentials {
    verifier: Verifier,
    failures: VecDeque<Instant>,
}

pub(crate) struct DashboardAuth {
    credentials: Mutex<Credentials>,
    setup: AtomicBool,
    code_file: PathBuf,
    sessions: Mutex<HashMap<String, Session>>,
    loopback: bool,
}

impl DashboardAuth {
    pub(crate) fn open(storage: &Storage, dir: &Path, loopback: bool) -> anyhow::Result<Self> {
        let db = storage.meta.lock().unwrap();
        db.execute_batch("CREATE TABLE IF NOT EXISTS dashboard_admin(
            id INTEGER PRIMARY KEY CHECK(id=1), salt BLOB NOT NULL, hash BLOB NOT NULL, rounds INTEGER NOT NULL
        )")?;
        let stored = db
            .query_row(
                "SELECT salt, hash, rounds FROM dashboard_admin WHERE id=1",
                [],
                |r| {
                    Ok(Verifier {
                        salt: r.get(0)?,
                        hash: r.get(1)?,
                        rounds: r.get(2)?,
                    })
                },
            )
            .optional()?;
        drop(db);
        let code_file = dir.join("setup-code");
        let setup = stored.is_none();
        let verifier = match stored {
            Some(v) => v,
            None if code_file.exists() => {
                // A service restart during setup must not invalidate the owner's code.
                let code = fs::read_to_string(&code_file)?;
                anyhow::ensure!(
                    URL_SAFE_NO_PAD.decode(code.trim())?.len() == 24,
                    "Unexpected setup-code file in the data directory"
                );
                Verifier::new(code.trim())?
            }
            None => {
                let code = URL_SAFE_NO_PAD.encode(random::<24>()?);
                let mut options = OpenOptions::new();
                options.create_new(true).write(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                let mut file = options.open(&code_file)?;
                writeln!(file, "{code}")?;
                file.sync_all()?;
                Verifier::new(&code)?
            }
        };
        Ok(Self {
            credentials: Mutex::new(Credentials {
                verifier,
                failures: VecDeque::new(),
            }),
            setup: AtomicBool::new(setup),
            code_file,
            sessions: Mutex::new(HashMap::new()),
            loopback,
        })
    }

    fn cookie(&self, value: &str, seconds: u64) -> String {
        let secure = if self.loopback { "" } else { "; Secure" };
        format!(
            "{COOKIE}={value}; Path=/api/v1; Max-Age={seconds}; HttpOnly; SameSite=Strict{secure}"
        )
    }

    fn session(&self, headers: &HeaderMap) -> Option<Session> {
        let key = token(headers)?;
        self.sessions
            .lock()
            .unwrap()
            .get(key)
            .filter(|s| s.expires > Instant::now())
            .cloned()
    }

    fn sign_in(&self) -> anyhow::Result<Response> {
        let key = URL_SAFE_NO_PAD.encode(random::<32>()?);
        let mut map = self.sessions.lock().unwrap();
        let now = Instant::now();
        map.retain(|_, s| s.expires > now);
        if map.len() >= LIMIT {
            let oldest = map.iter().min_by_key(|(_, s)| s.expires).unwrap().0.clone();
            map.remove(&oldest).unwrap().revoked.cancel();
        }
        map.insert(
            key.clone(),
            Session {
                expires: now + TTL,
                revoked: CancellationToken::new(),
            },
        );
        Ok((
            StatusCode::NO_CONTENT,
            [(header::SET_COOKIE, self.cookie(&key, TTL.as_secs()))],
        )
            .into_response())
    }

    fn authenticate(
        &self,
        storage: &Storage,
        operation: Operation,
        form: Form,
    ) -> anyhow::Result<Response> {
        // Run on the blocking pool. Serializing attempts also makes setup one-shot.
        let Ok(mut creds) = self.credentials.try_lock() else {
            return Ok(limited());
        };
        let setup = self.setup.load(Ordering::Acquire);
        if setup != matches!(operation, Operation::Setup) {
            return Ok(StatusCode::CONFLICT.into_response());
        }
        let now = Instant::now();
        creds
            .failures
            .retain(|at| now.duration_since(*at) < Duration::from_secs(60));
        if creds.failures.len() >= 5 {
            return Ok(limited());
        }
        let presented = match operation {
            Operation::Login => &form.password,
            Operation::Setup => form.code.trim(),
            Operation::Change => &form.current,
        };
        if !creds.verifier.matches(presented)
            || (matches!(operation, Operation::Login) && form.username != "admin")
        {
            creds.failures.push_back(now);
            return Ok(StatusCode::UNAUTHORIZED.into_response());
        }
        if !matches!(operation, Operation::Login) {
            if !(8..=128).contains(&form.password.chars().count())
                || form.password.trim().is_empty()
            {
                return Ok(StatusCode::UNPROCESSABLE_ENTITY.into_response());
            }
            let verifier = Verifier::new(&form.password)?;
            storage.meta.lock().unwrap().execute(
                "INSERT OR REPLACE INTO dashboard_admin(id,salt,hash,rounds) VALUES(1,?,?,?)",
                params![verifier.salt, verifier.hash, verifier.rounds.get()],
            )?;
            creds.verifier = verifier;
            self.setup.store(false, Ordering::Release);
            if setup && fs::remove_file(&self.code_file).is_err() {
                tracing::warn!("Could not remove the invalidated setup code");
            }
            for (_, s) in self.sessions.lock().unwrap().drain() {
                s.revoked.cancel();
            }
        }
        creds.failures.clear();
        self.sign_in()
    }
}

fn token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|s| s.split(';'))
        .filter_map(|s| s.trim().split_once('='))
        .find_map(|(name, value)| (name == COOKIE).then_some(value))
}

fn limited() -> Response {
    (StatusCode::TOO_MANY_REQUESTS, [(header::RETRY_AFTER, "60")]).into_response()
}

pub(crate) async fn require_session(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let Some(auth) = &state.auth else {
        return next.run(req).await;
    };
    let Some(session) = auth.session(req.headers()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let response = next.run(req).await;
    // Stream revocation covers live telemetry, container logs and directory scans.
    if response
        .headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|v| v.as_bytes().starts_with(b"text/event-stream"))
    {
        response.map(|body| Body::from_stream(body.into_data_stream().take_until(session.ended())))
    } else {
        response
    }
}

pub(crate) async fn status(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Json<serde_json::Value> {
    let Some(auth) = &state.auth else {
        return Json(json!({"enabled":false,"authenticated":true,"setup":false}));
    };
    let session = auth.session(&headers);
    Json(
        json!({"enabled":true,"authenticated":session.is_some(),"setup":auth.setup.load(Ordering::Acquire),
        "remaining_ms":session.map(|s|s.expires.saturating_duration_since(Instant::now()).as_millis())}),
    )
}

#[derive(Deserialize)]
pub(crate) struct Form {
    #[serde(default)]
    username: String,
    password: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    current: String,
}

#[derive(Clone, Copy)]
enum Operation {
    Setup,
    Login,
    Change,
}

async fn attempt(state: Arc<AppState>, operation: Operation, form: Form) -> Response {
    match tokio::task::spawn_blocking(move || match &state.auth {
        Some(auth) => auth.authenticate(&state.storage, operation, form),
        None => Ok(StatusCode::NOT_FOUND.into_response()),
    })
    .await
    {
        Ok(Ok(response)) => response,
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

pub(crate) async fn setup(State(state): State<Arc<AppState>>, Json(form): Json<Form>) -> Response {
    attempt(state, Operation::Setup, form).await
}
pub(crate) async fn login(State(state): State<Arc<AppState>>, Json(form): Json<Form>) -> Response {
    attempt(state, Operation::Login, form).await
}
pub(crate) async fn change(State(state): State<Arc<AppState>>, Json(form): Json<Form>) -> Response {
    attempt(state, Operation::Change, form).await
}
pub(crate) async fn logout(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let Some(auth) = &state.auth else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if let Some(key) = token(&headers) {
        if let Some(session) = auth.sessions.lock().unwrap().remove(key) {
            session.revoked.cancel();
        }
    }
    (
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, auth.cookie("", 0))],
    )
        .into_response()
}
