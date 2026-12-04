//! One tray icon and one engine: a second launch asks the first to come forward.
//!
//! A TCP loopback lock instead of a plugin (the suite already treats loopback as
//! trusted and this needs no new dependency). The greeting is checked so an
//! unrelated process on the same port is not mistaken for another instance.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

const PORT: u16 = 47_654;
const GREETING: &[u8] = b"tokensafe-desktop\n";

/// The listener when this process is the first instance, None when another one
/// already owns the tray.
pub fn acquire() -> Option<TcpListener> {
    TcpListener::bind(("127.0.0.1", PORT)).ok()
}

pub fn ask_existing_to_show() -> bool {
    let mut stream = match TcpStream::connect(("127.0.0.1", PORT)) {
        Ok(stream) => stream,
        Err(_) => return false,
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(600)));
    let mut greeting = [0u8; 20];
    let read = stream.read(&mut greeting).unwrap_or(0);
    if &greeting[..read] != GREETING {
        return false;
    }
    stream.write_all(b"show\n").is_ok()
}

pub fn serve(listener: TcpListener, on_show: impl Fn() + Send + 'static) {
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let _ = stream.write_all(GREETING);
            let mut command = [0u8; 16];
            let read = stream.read(&mut command).unwrap_or(0);
            if command[..read].starts_with(b"show") {
                on_show();
            }
        }
    });
}
