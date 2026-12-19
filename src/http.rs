//! The HTTP client GPUI's `img()` fetches through.
//!
//! GPUI ships the trait but no client. This one is reqwest on a small tokio runtime of
//! its own: GPUI's executor is not tokio, so each request is spawned onto that runtime
//! and GPUI awaits the join handle.

use gpui::http_client::http::HeaderValue;
use gpui::http_client::{AsyncBody, HttpClient, Inner, Request, Response, Url};
use std::sync::Arc;
use tokio::runtime::Handle;

pub struct ReqwestClient {
    client: reqwest::Client,
    rt: Handle,
}

impl ReqwestClient {
    pub fn new(rt: Handle) -> Self {
        Self { client: reqwest::Client::new(), rt }
    }
}

/// Starts the image runtime and hands GPUI the client. The runtime lives as long as
/// the app, so it is leaked rather than stored.
pub fn install(cx: &mut gpui::App) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("stoatapp-http")
        .enable_all()
        .build()
        .expect("image runtime starts");
    let handle = rt.handle().clone();
    std::mem::forget(rt);
    cx.set_http_client(Arc::new(ReqwestClient::new(handle)));
}

impl HttpClient for ReqwestClient {
    fn user_agent(&self) -> Option<&HeaderValue> {
        None
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(&self, req: Request<AsyncBody>) -> futures_util::future::BoxFuture<'static, anyhow::Result<Response<AsyncBody>>> {
        let (parts, body) = req.into_parts();
        let mut builder = self.client.request(parts.method, parts.uri.to_string()).headers(parts.headers);
        match body.0 {
            Inner::Empty => {}
            Inner::Bytes(cursor) => builder = builder.body(cursor.into_inner()),
            // Image loading never streams a request body.
            Inner::AsyncReader(_) => return Box::pin(async { Err(anyhow::anyhow!("streaming request bodies are not supported")) }),
        }
        let task = self.rt.spawn(async move {
            let resp = builder.send().await?;
            let mut out = Response::builder().status(resp.status());
            if let Some(headers) = out.headers_mut() {
                *headers = resp.headers().clone();
            }
            let bytes = resp.bytes().await?;
            Ok(out.body(AsyncBody::from_bytes(bytes))?)
        });
        Box::pin(async move { task.await? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::http_client::{AsyncBody, HttpClient, Inner, Request};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn http_get_maps_status_and_body() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let url = format!("http://{}/avatar.png", listener.local_addr().unwrap());
        rt.spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            sock.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 4\r\nconnection: close\r\n\r\nnope").await.unwrap();
        });

        let client = ReqwestClient::new(rt.handle().clone());
        let req = Request::get(url).body(AsyncBody::empty()).unwrap();
        let resp = rt.block_on(client.send(req)).expect("a 404 is a response, not an error");
        assert_eq!(resp.status(), 404);
        let Inner::Bytes(body) = resp.into_body().0 else { panic!("body should be buffered") };
        assert_eq!(body.into_inner().as_ref(), b"nope");
    }
}
