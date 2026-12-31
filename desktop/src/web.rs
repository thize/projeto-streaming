//! Sinalização de sala única, isolada por processo. SDP nunca vai para o disco.
use anyhow::{Result, ensure};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, header},
    response::Html,
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;

/// Resolve the OS route without transmitting a probe or printing addresses.
pub fn route(dst: SocketAddr) -> Result<()> {
    ensure!(dst.port() != 0 && !dst.ip().is_unspecified() && !dst.ip().is_multicast());
    let socket = std::net::UdpSocket::bind(if dst.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })?;
    socket.connect(dst)?;
    let src = socket.local_addr()?.ip();
    let scope = match src {
        ip if ip.is_loopback() => "loopback",
        std::net::IpAddr::V4(a) if a.is_private() => "private",
        std::net::IpAddr::V6(a) if a.is_unique_local() => "private",
        _ => "other",
    };
    println!(
        "{}",
        json!({"family":if dst.is_ipv4(){4}else{6},"source":scope,"route_available":true,"reachability_tested":false})
    );
    Ok(())
}
fn key() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}
fn same(a: &str, b: &str) -> bool {
    !a.is_empty() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}
const TTL: Duration = Duration::from_secs(120);
struct Guest {
    id: String,
    token: String,
    expires: Instant,
    claimed: bool,
    offer: Option<String>,
    answer: Option<String>,
}
/// A code shown on a TV, waiting for the owner to type it into the panel.
struct Pairing {
    code: String,
    secret: String,
    expires: Instant,
    token: Option<String>,
}
// No 0/O, 1/I/L: the code is read from across the room.
const CODE_ALPHABET: &[u8; 31] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
fn code() -> String {
    let mut out = String::with_capacity(8);
    while out.len() < 8 {
        // Reject the top of the byte range so every symbol is equally likely.
        for b in rand::random::<[u8; 32]>() {
            if b < 248 && out.len() < 8 {
                out.push(CODE_ALPHABET[usize::from(b) % 31] as char);
            }
        }
    }
    out
}
struct Room {
    tv: Vec<Pairing>,
    base: String,
    host: String,
    guests: Vec<Guest>,
    ice: Value,
    catalog: Option<Arc<Mutex<crate::extras::HostCatalog>>>,
}
type Shared = Arc<Mutex<Room>>;
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Request {
    op: String,
    id: String,
    sdp: String,
}
impl Room {
    fn invite(&mut self, now: Instant) -> Result<(String, String, String), StatusCode> {
        if self.guests.len() >= 4 {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        let token = key();
        let id = key()[..12].to_string();
        let url = format!("{}/#guest={token}", self.base);
        let qr = qrcode::QrCode::new(&url)
            .map_err(|_| StatusCode::BAD_REQUEST)?
            .render::<qrcode::render::svg::Color>()
            .build();
        self.guests.push(Guest {
            id: id.clone(),
            token: token.clone(),
            expires: now + TTL,
            claimed: false,
            offer: None,
            answer: None,
        });
        Ok((id, url, qr))
    }
    fn tv_start(&mut self, now: Instant) -> Result<Value, StatusCode> {
        self.tv.retain(|p| p.expires > now);
        if self.tv.len() >= 8 {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        let mut new = code();
        while self.tv.iter().any(|p| p.code == new) {
            new = code();
        }
        let secret = key();
        let reply = json!({"code":new,"secret":secret,"expires":TTL.as_secs()});
        self.tv.push(Pairing {
            code: new,
            secret,
            expires: now + TTL,
            token: None,
        });
        Ok(reply)
    }
    fn tv_poll(&mut self, secret: &str, now: Instant) -> Result<Value, StatusCode> {
        self.tv.retain(|p| p.expires > now);
        let i = self
            .tv
            .iter()
            .position(|p| same(secret, &p.secret))
            .ok_or(StatusCode::UNAUTHORIZED)?;
        if self.tv[i].token.is_none() {
            return Ok(json!({"token":null}));
        }
        Ok(json!({"token":self.tv.remove(i).token}))
    }
    fn tv_approve(&mut self, typed: &str, now: Instant) -> Result<Value, StatusCode> {
        self.tv.retain(|p| p.expires > now);
        let typed: String = typed
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| c.to_ascii_uppercase())
            .collect();
        let i = self
            .tv
            .iter()
            .position(|p| same(&typed, &p.code))
            .ok_or(StatusCode::NOT_FOUND)?;
        if self.tv[i].token.is_some() {
            return Err(StatusCode::CONFLICT);
        }
        let (id, _, _) = self.invite(now)?;
        self.tv[i].token = self.guests.last().map(|g| g.token.clone());
        // The TV gets as long to collect the invitation as the invitation lasts.
        self.tv[i].expires = now + TTL;
        Ok(json!({"id":id}))
    }
    fn call(&mut self, bearer: &str, req: Request, now: Instant) -> Result<Value, StatusCode> {
        let denied = StatusCode::FORBIDDEN;
        let owner = same(bearer, &self.host);
        self.guests.retain(|g| g.expires > now);
        if owner {
            match req.op.as_str() {
                "invite" => {
                    let (id, url, qr) = self.invite(now)?;
                    return Ok(json!({"url":url,"qr":qr,"id":id}));
                }
                "tv" => return self.tv_approve(&req.id, now),
                "list" => {
                    return Ok(
                        json!({"peers":self.guests.iter().map(|g|json!({"id":g.id,"claimed":g.claimed,"answer":g.answer})).collect::<Vec<_>>(),"ice":self.ice}),
                    );
                }
                "revoke" => {
                    self.guests.retain(|g| g.id != req.id);
                    return Ok(json!({}));
                }
                "catalog" => {
                    let Some(catalog) = self.catalog.as_ref() else {
                        return Ok(json!({
                            "names": [],
                            "state": {
                                "v": 1,
                                "running": [],
                                "owned": [],
                                "result": "unavailable",
                                "index": -1
                            }
                        }));
                    };
                    let mut guard = catalog
                        .lock()
                        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                    let names: Value = guard
                        .names_json()
                        .ok()
                        .and_then(|s| serde_json::from_str(&s).ok())
                        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
                    let (state_raw, _) = guard.snapshot("state", -1);
                    let state: Value = serde_json::from_str(&state_raw)
                        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                    return Ok(json!({"names": names, "state": state}));
                }
                _ => {}
            }
        }
        let g = self
            .guests
            .iter_mut()
            .find(|g| {
                if owner {
                    g.id == req.id
                } else {
                    same(bearer, &g.token)
                }
            })
            .ok_or(denied)?;
        match (req.op.as_str(), owner, g.claimed) {
            ("join", false, false) => {
                g.claimed = true;
                g.token = key();
                g.expires = now + Duration::from_secs(3600 * 4);
                Ok(json!({"token":g.token,"id":g.id,"ice":self.ice}))
            }
            ("poll", false, true) => Ok(json!({"offer":g.offer})),
            ("offer", true, true) if g.offer.is_none() && req.sdp.starts_with("v=0") => {
                g.offer = Some(req.sdp);
                Ok(json!({}))
            }
            ("answer", false, true)
                if g.offer.is_some() && g.answer.is_none() && req.sdp.starts_with("v=0") =>
            {
                g.answer = Some(req.sdp);
                Ok(json!({}))
            }
            _ => Err(denied),
        }
    }
}
fn bearer(headers: &HeaderMap) -> Result<&str, StatusCode> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)
}
/// Lock the room, refusing requests that do not come from its own page.
fn same_origin<'a>(
    state: &'a Shared,
    headers: &HeaderMap,
) -> Result<MutexGuard<'a, Room>, StatusCode> {
    let room = state
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if headers.get(header::ORIGIN).and_then(|h| h.to_str().ok()) != Some(room.base.as_str()) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(room)
}
async fn api(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(req): Json<Request>,
) -> Result<Json<Value>, StatusCode> {
    let token = bearer(&headers)?;
    same_origin(&state, &headers)?
        .call(token, req, Instant::now())
        .map(Json)
}
async fn tv_start(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(_): Json<serde_json::Map<String, Value>>,
) -> Result<Json<Value>, StatusCode> {
    same_origin(&state, &headers)?
        .tv_start(Instant::now())
        .map(Json)
}
async fn tv_poll(
    State(state): State<Shared>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    let secret = bearer(&headers)?;
    same_origin(&state, &headers)?
        .tv_poll(secret, Instant::now())
        .map(Json)
}
pub async fn run(addr: SocketAddr) -> Result<()> {
    ensure!(
        addr.ip().is_loopback(),
        "Use loopback. Para LAN configure um proxy HTTPS e STREAM_ORIGIN"
    );
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let base = std::env::var("STREAM_ORIGIN").map_or_else(
        |_| Ok(format!("http://{}", listener.local_addr()?)),
        |s| -> Result<String> {
            ensure!(
                s.starts_with("https://")
                    && s.len() > 8
                    && s[8..]
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b))
            );
            Ok(s)
        },
    )?;
    let stun = std::env::var("STREAM_STUN").ok();
    ensure!(
        stun.as_ref()
            .is_none_or(|s| s.starts_with("stun:") && s.len() < 256)
    );
    let mut servers = Vec::new();
    if let Some(url) = stun {
        servers.push(json!({"urls":url}));
    }
    if let Ok(url) = std::env::var("STREAM_TURN") {
        let username = std::env::var("STREAM_TURN_USER")?;
        let credential = std::env::var("STREAM_TURN_PASSWORD")?;
        ensure!(
            (url.starts_with("turn:") || url.starts_with("turns:"))
                && url.len() < 256
                && !url.contains(['@', '/', ' '])
                && !username.is_empty()
                && !credential.is_empty(),
            "configuração TURN inválida"
        );
        servers.push(json!({"urls":url,"username":username,"credential":credential}));
    }
    let relay = std::env::var("STREAM_RELAY_ONLY").as_deref() == Ok("1");
    ensure!(
        !relay || std::env::var("STREAM_TURN").is_ok(),
        "relay requer TURN"
    );
    let catalog = if std::env::var("STREAM_LIBRARY").as_deref() == Ok("1") {
        match std::env::var_os("STREAM_CATALOG_FILE") {
            Some(path) if !path.is_empty() => Some(Arc::new(Mutex::new(
                crate::extras::HostCatalog::load(std::path::Path::new(&path))?,
            ))),
            _ => None,
        }
    } else {
        None
    };
    let host = key();
    println!("{base}/#host={host}");
    let room = Room {
        tv: vec![],
        base,
        host,
        guests: vec![],
        ice: json!({"iceServers":servers,"iceTransportPolicy":if relay{"relay"}else{"all"}}),
        catalog,
    };
    let app=Router::new().route("/",get(||async{Html(include_str!("../../web/index.html"))}))
.route("/stream.png",get(||async{([(header::CONTENT_TYPE,"image/png")],include_bytes!("../assets/stream-96.png").as_slice())}))
.route("/app.js",get(||async{([(header::CONTENT_TYPE,"text/javascript; charset=utf-8")],include_str!("../../web/built/app.js"))}))
.route("/tv",get(||async{Html(include_str!("../../web/tv.html"))}))
.route("/tv.js",get(||async{([(header::CONTENT_TYPE,"text/javascript; charset=utf-8")],include_str!("../../web/built/tv.js"))}))
.route("/tv/start",post(tv_start))
.route("/tv/poll",post(tv_poll))
.route("/api",post(api)).layer(DefaultBodyLimit::max(96*1024))
.layer(axum::middleware::map_response(|mut r:axum::response::Response|async move{
let h=r.headers_mut();
h.insert(header::CACHE_CONTROL,"no-store".parse().unwrap());
h.insert(header::CONTENT_SECURITY_POLICY,"default-src 'self'; style-src 'unsafe-inline'; media-src blob:; img-src 'self' blob:; frame-ancestors 'none'; base-uri 'none'; object-src 'none'".parse().unwrap());
h.insert(header::REFERRER_POLICY,"no-referrer".parse().unwrap());r
}))
.with_state(Arc::new(Mutex::new(room)));
    axum::serve(listener, app).await?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invitation_lifecycle() {
        let mut r = Room {
            tv: vec![],
            base: "http://localhost".into(),
            host: "owner".into(),
            guests: vec![],
            ice: json!({}),
            catalog: None,
        };
        let now = Instant::now();
        let req = |op: &str| Request {
            op: op.into(),
            ..Default::default()
        };
        assert!(r.call("anonymous", req("invite"), now).is_err());
        r.call("owner", req("invite"), now).unwrap();
        let first = r.guests[0].token.clone();
        assert!(r.call(&first, req("join"), now + TTL).is_err());
        r.call("owner", req("invite"), now).unwrap();
        let g = r.guests[0].token.clone();
        let login = r.call(&g, req("join"), now).unwrap();
        assert!(r.call(&g, req("join"), now).is_err());
        let session = login["token"].as_str().unwrap();
        assert!(r.call(session, req("list"), now).is_err());
        assert!(r.call(session, req("poll"), now).is_ok());
        r.call(
            "owner",
            Request {
                id: r.guests[0].id.clone(),
                ..req("revoke")
            },
            now,
        )
        .unwrap();
        assert!(r.call(session, req("poll"), now).is_err())
    }

    #[test]
    fn catalog_is_owner_only_and_read_only() {
        let mut r = Room {
            tv: vec![],
            base: "http://localhost".into(),
            host: "owner".into(),
            guests: vec![],
            ice: json!({}),
            catalog: None,
        };
        let now = Instant::now();
        let req = |op: &str| Request {
            op: op.into(),
            ..Default::default()
        };
        assert!(r.call("anonymous", req("catalog"), now).is_err());
        r.call("owner", req("invite"), now).unwrap();
        let g = r.guests[0].token.clone();
        let login = r.call(&g, req("join"), now).unwrap();
        let session = login["token"].as_str().unwrap();
        assert!(r.call(session, req("catalog"), now).is_err());
        let empty = r.call("owner", req("catalog"), now).unwrap();
        assert_eq!(empty["names"], json!([]));
        assert_eq!(empty["state"]["v"], 1);
    }

    fn room() -> Room {
        Room {
            tv: vec![],
            base: "http://localhost".into(),
            host: "owner".into(),
            guests: vec![],
            ice: json!({}),
            catalog: None,
        }
    }
    fn approve(r: &mut Room, who: &str, code: &str, now: Instant) -> Result<Value, StatusCode> {
        r.call(
            who,
            Request {
                op: "tv".into(),
                id: code.into(),
                ..Default::default()
            },
            now,
        )
    }
    fn text(v: &Value, name: &str) -> String {
        v[name].as_str().unwrap().to_string()
    }

    #[test]
    fn tv_pairing_delivers_one_invitation_once() {
        let (mut r, now) = (room(), Instant::now());
        let pending = r.tv_start(now).unwrap();
        let (code, secret) = (text(&pending, "code"), text(&pending, "secret"));
        assert_eq!(pending["expires"], 120);
        assert_eq!(code.len(), 8);
        assert!(code.bytes().all(|b| CODE_ALPHABET.contains(&b)));
        assert_eq!(r.tv_poll(&secret, now).unwrap(), json!({"token":null}));
        let id = text(&approve(&mut r, "owner", &code, now).unwrap(), "id");
        assert_eq!(r.guests[0].id, id);
        assert_eq!(
            approve(&mut r, "owner", &code, now),
            Err(StatusCode::CONFLICT)
        );
        let token = text(&r.tv_poll(&secret, now).unwrap(), "token");
        assert_eq!(r.tv_poll(&secret, now), Err(StatusCode::UNAUTHORIZED));
        assert_eq!(
            approve(&mut r, "owner", &code, now),
            Err(StatusCode::NOT_FOUND)
        );
        let join = Request {
            op: "join".into(),
            ..Default::default()
        };
        assert!(r.call(&token, join, now).is_ok());
    }

    #[test]
    fn tv_code_is_normalized_and_expires() {
        let (mut r, now) = (room(), Instant::now());
        let pending = r.tv_start(now).unwrap();
        let (code, secret) = (text(&pending, "code"), text(&pending, "secret"));
        assert_eq!(
            approve(&mut r, "owner", "00000000", now),
            Err(StatusCode::NOT_FOUND)
        );
        assert_eq!(
            approve(&mut r, "owner", "", now),
            Err(StatusCode::NOT_FOUND)
        );
        assert_eq!(r.tv_poll("", now), Err(StatusCode::UNAUTHORIZED));
        assert_eq!(
            approve(&mut r, "owner", &code, now + TTL),
            Err(StatusCode::NOT_FOUND)
        );
        assert_eq!(r.tv_poll(&secret, now + TTL), Err(StatusCode::UNAUTHORIZED));
        let code = text(&r.tv_start(now).unwrap(), "code").to_lowercase();
        let typed = format!(" {} - {} ", &code[..4], &code[4..]);
        assert!(approve(&mut r, "owner", &typed, now).is_ok());
    }

    #[test]
    fn tv_pairing_respects_limits_and_ownership() {
        let (mut r, now) = (room(), Instant::now());
        let codes: Vec<String> = (0..8)
            .map(|_| text(&r.tv_start(now).unwrap(), "code"))
            .collect();
        assert_eq!(r.tv_start(now), Err(StatusCode::TOO_MANY_REQUESTS));
        assert!(r.tv_start(now + TTL).is_ok());
        r.tv.clear();
        let codes: Vec<String> = codes
            .iter()
            .take(5)
            .map(|_| text(&r.tv_start(now).unwrap(), "code"))
            .collect();
        assert_eq!(
            approve(&mut r, "anonymous", &codes[0], now),
            Err(StatusCode::FORBIDDEN)
        );
        approve(&mut r, "owner", &codes[0], now).unwrap();
        let guest = r.guests[0].token.clone();
        let join = Request {
            op: "join".into(),
            ..Default::default()
        };
        let session = text(&r.call(&guest, join, now).unwrap(), "token");
        assert_eq!(
            approve(&mut r, &session, &codes[1], now),
            Err(StatusCode::FORBIDDEN)
        );
        for code in &codes[1..4] {
            approve(&mut r, "owner", code, now).unwrap();
        }
        assert_eq!(
            approve(&mut r, "owner", &codes[4], now),
            Err(StatusCode::TOO_MANY_REQUESTS)
        );
    }

    #[tokio::test]
    async fn tv_requests_need_the_room_origin() {
        let state: Shared = Arc::new(Mutex::new(room()));
        let headers = |origin: Option<&str>, secret: &str| {
            let mut h = HeaderMap::new();
            if let Some(origin) = origin {
                h.insert(header::ORIGIN, origin.parse().unwrap());
            }
            h.insert(
                header::AUTHORIZATION,
                format!("Bearer {secret}").parse().unwrap(),
            );
            h
        };
        for wrong in [None, Some("http://evil.example")] {
            let refused = tv_start(
                State(state.clone()),
                headers(wrong, ""),
                Json(Default::default()),
            )
            .await;
            assert_eq!(refused.err(), Some(StatusCode::FORBIDDEN));
            let refused = tv_poll(State(state.clone()), headers(wrong, "x")).await;
            assert_eq!(refused.err(), Some(StatusCode::FORBIDDEN));
        }
        let ok = Some("http://localhost");
        let Json(pending) = tv_start(
            State(state.clone()),
            headers(ok, ""),
            Json(Default::default()),
        )
        .await
        .unwrap();
        let secret = text(&pending, "secret");
        assert!(tv_poll(State(state), headers(ok, &secret)).await.is_ok());
    }
}
