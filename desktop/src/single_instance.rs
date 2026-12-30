//! One copy per user: a second launch hands its .torrent files to the first one and quits.

use std::io::{Read, Write};
use std::path::PathBuf;

use interprocess::local_socket::traits::{ListenerExt, Stream as _};
use interprocess::local_socket::{GenericNamespaced, Listener, ListenerOptions, Stream, ToNsName};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct Launch {
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

pub enum Claim {
    /// Another copy runs and got the arguments.
    Forwarded,
    /// This copy is the first; it answers the next launches.
    First(Option<Listener>),
}

fn socket_name() -> String {
    let user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default();
    let user: String = user.chars().filter(char::is_ascii_alphanumeric).collect();
    format!("{}-{user}.sock", crate::platform::IDENTIFIER)
}

pub fn claim(launch: &Launch, restarted: bool) -> Claim {
    let Ok(name) = socket_name().to_ns_name::<GenericNamespaced>() else {
        return Claim::First(None);
    };
    if !restarted
        && let Ok(mut stream) = Stream::connect(name.clone())
        && let Ok(message) = serde_json::to_vec(launch)
        && stream.write_all(&message).is_ok()
    {
        return Claim::Forwarded;
    }
    Claim::First(ListenerOptions::new().name(name).try_overwrite(true).create_sync().ok())
}

/// Answers the next launches on a thread of its own.
pub fn serve(listener: Listener, on_launch: impl Fn(Launch) + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || {
            for mut stream in listener.incoming().filter_map(Result::ok) {
                let mut message = Vec::new();
                if stream.read_to_end(&mut message).is_ok()
                    && let Ok(launch) = serde_json::from_slice::<Launch>(&message)
                {
                    on_launch(launch);
                }
            }
        });
}
