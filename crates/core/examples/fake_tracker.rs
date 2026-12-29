//! A local HTTP tracker that prints every request it receives and answers with a fixed swarm.
//!
//! cargo run -p ratiomaster-core --example fake_tracker -- [port] [interval seconds]
//! Then use a torrent whose announce address is http://127.0.0.1:<port>/announce.

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let port: u16 = args.next().and_then(|a| a.parse().ok()).unwrap_or(6969);
    let interval: u32 = args.next().and_then(|a| a.parse().ok()).unwrap_or(120);
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    println!("Fake tracker on http://127.0.0.1:{port}/announce (interval {interval} s)");
    loop {
        let (mut stream, peer) = listener.accept().await?;
        tokio::spawn(async move {
            let mut data = Vec::new();
            let mut buffer = [0u8; 4096];
            while !data.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buffer).await {
                    Ok(0) | Err(_) => return,
                    Ok(read) => data.extend_from_slice(&buffer[..read]),
                }
            }
            let request: String = data.iter().map(|&b| char::from(b)).collect();
            println!("--- {peer}\n{}", request.trim_end());
            let body = if request.contains("/scrape") {
                "d5:filesdee".to_owned()
            } else {
                format!("d8:completei128e10:incompletei17e8:intervali{interval}e12:min intervali60e5:peers0:e")
            };
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(answer.as_bytes()).await;
        });
    }
}
