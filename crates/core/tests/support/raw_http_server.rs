#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

type Respond = dyn Fn(&str) -> Vec<u8> + Send + Sync;

/// A loopback server that records each request byte for byte and sends back raw bytes.
pub struct RawHttpServer {
    pub port: u16,
    requests: Arc<Mutex<Vec<String>>>,
    task: JoinHandle<()>,
}

impl RawHttpServer {
    pub async fn start(respond: impl Fn(&str) -> Vec<u8> + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let respond: Arc<Respond> = Arc::new(respond);
        let recorded = requests.clone();
        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut data = Vec::new();
                let mut buffer = [0u8; 4096];
                while !latin1(&data).contains("\r\n\r\n") {
                    match stream.read(&mut buffer).await {
                        Ok(0) | Err(_) => break,
                        Ok(read) => data.extend_from_slice(&buffer[..read]),
                    }
                }
                let request = latin1(&data);
                recorded.lock().unwrap().push(request.clone());
                let _ = stream.write_all(&respond(&request)).await;
                let _ = stream.shutdown().await;
            }
        });
        Self { port, requests, task }
    }

    pub fn url(&self, path_and_query: &str) -> String {
        format!("http://127.0.0.1:{}{path_and_query}", self.port)
    }

    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

impl Drop for RawHttpServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

pub fn answer(head: &str, body: &[u8]) -> Vec<u8> {
    let mut data: Vec<u8> = format!("{}\r\n\r\n", head.replace('\n', "\r\n")).into_bytes();
    data.extend_from_slice(body);
    data
}

pub fn ok(body: &[u8], extra_headers: &str) -> Vec<u8> {
    let extra = if extra_headers.is_empty() {
        String::new()
    } else {
        format!("\n{extra_headers}")
    };
    answer(&format!("HTTP/1.1 200 OK\nContent-Length: {}{extra}", body.len()), body)
}
