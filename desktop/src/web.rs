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
    sync::{Arc, Mutex},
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
struct Room {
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
    fn call(&mut self, bearer: &str, req: Request, now: Instant) -> Result<Value, StatusCode> {
        let denied = StatusCode::FORBIDDEN;
        let owner = same(bearer, &self.host);
        self.guests.retain(|g| g.expires > now);
        if owner {
            match req.op.as_str() {
                "invite" => {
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
                        token,
                        expires: now + TTL,
                        claimed: false,
                        offer: None,
                        answer: None,
                    });
                    return Ok(json!({"url":url,"qr":qr,"id":id}));
                }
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
async fn api(
    State(state): State<Shared>,
    headers: HeaderMap,
    Json(req): Json<Request>,
) -> Result<Json<Value>, StatusCode> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let mut room = state
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if headers.get(header::ORIGIN).and_then(|h| h.to_str().ok()) != Some(room.base.as_str()) {
        return Err(StatusCode::FORBIDDEN);
    }
    room.call(token, req, Instant::now()).map(Json)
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
        base,
        host,
        guests: vec![],
        ice: json!({"iceServers":servers,"iceTransportPolicy":if relay{"relay"}else{"all"}}),
        catalog,
    };
    let app=Router::new().route("/",get(||async{Html(include_str!("../../web/index.html"))}))
.route("/app.js",get(||async{([(header::CONTENT_TYPE,"text/javascript; charset=utf-8")],include_str!("../../web/built/app.js"))}))
.route("/api",post(api)).layer(DefaultBodyLimit::max(96*1024))
.layer(axum::middleware::map_response(|mut r:axum::response::Response|async move{
let h=r.headers_mut();
h.insert(header::CACHE_CONTROL,"no-store".parse().unwrap());
h.insert(header::CONTENT_SECURITY_POLICY,"default-src 'self'; style-src 'unsafe-inline'; media-src blob:; img-src blob:; frame-ancestors 'none'; base-uri 'none'; object-src 'none'".parse().unwrap());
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
}
