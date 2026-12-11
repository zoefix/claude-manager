//! A server on a local port in front of the fake account server: it serves the relay's
//! WebSocket and the phone endpoints itself (`/v1/relay`, `/v1/phone/sign-in-codes`,
//! `/v1/devices`, `/v1/push` and `/v1/live`, whose notifications and summaries it keeps) and
//! passes every other request on unchanged.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::header::{HeaderValue, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, SEC_WEBSOCKET_PROTOCOL};
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::Role;

pub const CODE: &str = "cmp_BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBA";

pub type Socket = WebSocketStream<TokioIo<hyper::upgrade::Upgraded>>;

/// A computer's relay socket, with what its upgrade said.
pub struct Upgraded {
    pub socket: Socket,
    pub authorization: String,
    pub device: String,
}

#[derive(Default)]
pub struct Recorded {
    pub codes: u32,
    pub deleted_codes: u32,
    pub removed_devices: Vec<String>,
    pub devices: Vec<String>,
    /// Removing a device answers 503 as a gateway would.
    pub fail_removals: bool,
    /// Every `POST /v1/push` body, in order.
    pub pushes: Vec<serde_json::Value>,
    /// Every `POST /v1/live` body, in order.
    pub lives: Vec<serde_json::Value>,
    /// Every request body the front was sent, as it came.
    pub bodies: Vec<Vec<u8>>,
}

pub struct Front {
    pub address: SocketAddr,
    pub sockets: mpsc::UnboundedReceiver<Upgraded>,
    recorded: Arc<Mutex<Recorded>>,
}

impl Front {
    pub async fn start(account_server: url::Url) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (sockets, received) = mpsc::unbounded_channel();
        let recorded = Arc::new(Mutex::new(Recorded::default()));
        let shared = Arc::new(Shared {
            account_server,
            sockets,
            recorded: Arc::clone(&recorded),
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
        });
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let shared = Arc::clone(&shared);
                tokio::spawn(async move {
                    let service = service_fn(move |request| {
                        let shared = Arc::clone(&shared);
                        async move { Ok::<_, Infallible>(shared.serve(request).await) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .with_upgrades()
                        .await;
                });
            }
        });
        Self {
            address,
            sockets: received,
            recorded,
        }
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    pub fn recorded(&self) -> MutexGuard<'_, Recorded> {
        self.recorded.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Shared {
    account_server: url::Url,
    sockets: mpsc::UnboundedSender<Upgraded>,
    recorded: Arc<Mutex<Recorded>>,
    http: reqwest::Client,
}

fn reply(status: StatusCode, body: &str) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(body.to_owned())));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert("content-type", HeaderValue::from_static("application/json"));
    response
}

impl Shared {
    fn recorded(&self) -> MutexGuard<'_, Recorded> {
        self.recorded.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn serve(&self, request: Request<Incoming>) -> Response<Full<Bytes>> {
        let path = request.uri().path().to_owned();
        let method = request.method().clone();
        let has_token = request
            .headers()
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("Bearer "));
        match (method.as_str(), path.as_str()) {
            ("GET", "/v1/relay") => self.upgrade(request),
            (_, "/v1/phone/sign-in-codes" | "/v1/phone/sign-in-codes/current" | "/v1/devices")
                if !has_token =>
            {
                reply(
                    StatusCode::UNAUTHORIZED,
                    r#"{"error":{"code":"unauthorized","message":"","params":{}}}"#,
                )
            }
            ("POST", "/v1/phone/sign-in-codes") => {
                self.recorded().codes += 1;
                let expires = jiff::Timestamp::now() + jiff::SignedDuration::from_secs(120);
                reply(
                    StatusCode::CREATED,
                    &format!(r#"{{"code":"{CODE}","expiresAt":"{expires}"}}"#),
                )
            }
            ("DELETE", "/v1/phone/sign-in-codes/current") => {
                self.recorded().deleted_codes += 1;
                reply(StatusCode::NO_CONTENT, "")
            }
            ("GET", "/v1/devices") => {
                let devices: Vec<String> = self
                    .recorded()
                    .devices
                    .iter()
                    .map(|id| format!(r#"{{"id":"{id}","kind":"phone","signedIn":true}}"#))
                    .collect();
                reply(
                    StatusCode::OK,
                    &format!(r#"{{"devices":[{}]}}"#, devices.join(",")),
                )
            }
            ("POST", "/v1/push") if has_token => {
                let body = self.body(request).await;
                let push = serde_json::from_slice(&body).unwrap_or_default();
                self.recorded().pushes.push(push);
                reply(StatusCode::OK, "{}")
            }
            ("POST", "/v1/live") if has_token => {
                let body = self.body(request).await;
                let live: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
                let results: Vec<String> = live["phones"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|phone| format!(r#"{{"device":{},"result":"stored"}}"#, phone["device"]))
                    .collect();
                self.recorded().lives.push(live);
                reply(
                    StatusCode::OK,
                    &format!(r#"{{"phones":[{}]}}"#, results.join(",")),
                )
            }
            ("DELETE", device) if device.starts_with("/v1/devices/") => {
                let id = device.trim_start_matches("/v1/devices/").to_owned();
                let mut recorded = self.recorded();
                if recorded.fail_removals {
                    return reply(StatusCode::SERVICE_UNAVAILABLE, "");
                }
                recorded.removed_devices.push(id);
                reply(StatusCode::NO_CONTENT, "")
            }
            _ => self.forward(request).await,
        }
    }

    async fn body(&self, request: Request<Incoming>) -> Bytes {
        let body = request
            .into_body()
            .collect()
            .await
            .map(|body| body.to_bytes())
            .unwrap_or_default();
        self.recorded().bodies.push(body.to_vec());
        body
    }

    fn upgrade(&self, request: Request<Incoming>) -> Response<Full<Bytes>> {
        let header = |name: &str| {
            request
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_owned()
        };
        if !header("sec-websocket-protocol").contains("cm-relay.1") {
            return reply(
                StatusCode::BAD_REQUEST,
                r#"{"error":{"code":"invalid_request","message":"","params":{"field":"protocol"}}}"#,
            );
        }
        let authorization = header("authorization");
        let device = header("x-cm-device");
        let accept = derive_accept_key(header(SEC_WEBSOCKET_KEY.as_str()).as_bytes());
        let sockets = self.sockets.clone();
        tokio::spawn(async move {
            let Ok(upgraded) = hyper::upgrade::on(request).await else {
                return;
            };
            let socket =
                WebSocketStream::from_raw_socket(TokioIo::new(upgraded), Role::Server, None).await;
            let _ = sockets.send(Upgraded {
                socket,
                authorization,
                device,
            });
        });
        let mut response = Response::new(Full::new(Bytes::new()));
        *response.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
        let headers = response.headers_mut();
        headers.insert("upgrade", HeaderValue::from_static("websocket"));
        headers.insert("connection", HeaderValue::from_static("Upgrade"));
        headers.insert(
            SEC_WEBSOCKET_ACCEPT,
            HeaderValue::from_str(&accept).unwrap(),
        );
        headers.insert(
            SEC_WEBSOCKET_PROTOCOL,
            HeaderValue::from_static("cm-relay.1"),
        );
        response
    }

    async fn forward(&self, request: Request<Incoming>) -> Response<Full<Bytes>> {
        let (parts, body) = request.into_parts();
        let body = body
            .collect()
            .await
            .map(|body| body.to_bytes())
            .unwrap_or_default();
        self.recorded().bodies.push(body.to_vec());
        let mut url = self.account_server.clone();
        url.set_path(parts.uri.path());
        url.set_query(parts.uri.query());
        let method = reqwest::Method::from_bytes(parts.method.as_str().as_bytes()).unwrap();
        let mut forwarded = self.http.request(method, url).body(body.to_vec());
        for (name, value) in &parts.headers {
            if name != "host" {
                forwarded = forwarded.header(name.as_str(), value.as_bytes());
            }
        }
        let Ok(answer) = forwarded.send().await else {
            return reply(StatusCode::BAD_GATEWAY, "");
        };
        let status = StatusCode::from_u16(answer.status().as_u16()).unwrap();
        let content_type = answer
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("application/json")
            .to_owned();
        let bytes = answer.bytes().await.unwrap_or_default();
        let mut response = Response::new(Full::new(bytes));
        *response.status_mut() = status;
        response.headers_mut().insert(
            "content-type",
            HeaderValue::from_str(&content_type).unwrap(),
        );
        response
    }
}
