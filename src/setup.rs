//! A small page for phones in the same network, to fill in the link there instead of with a remote control.
//! It is only there while the TV shows its address, which has a code in it that nobody else knows.
//! The Android app has the same in MainActivity.java.

use crate::source::{PAGE, PORT, SENT};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, atomic::{AtomicBool, Ordering::Relaxed}};
use std::time::{Duration, Instant};



pub struct Setup {
    pub address: String,
    pub port: u16,
    stop: Arc<AtomicBool>,
    got: Receiver<String>,
}
impl Setup {
    pub fn start(code: &str, wake: impl Fn() + Send + 'static) -> Result<Setup, String> {
        let l = TcpListener::bind(("0.0.0.0", PORT)).or_else(|_| TcpListener::bind(("0.0.0.0", 0))).map_err(|e| e.to_string())?;
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = l.local_addr().map_err(|e| e.to_string())?.port();
        let ip = home_address().ok_or("This device is not in a network.")?;
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, got) = channel();
        let (s, c) = (stop.clone(), code.to_string());
        std::thread::spawn(move || {
            while !s.load(Relaxed) {
                match l.accept() {
                    Ok((c2, _)) => {
                        if answer(c2, &c, &tx).is_some() {
                            wake();
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(40)),
                    Err(_) => std::thread::sleep(Duration::from_millis(200)),
                }
            }
        });
        Ok(Setup { address: format!("http://{ip}:{port}/{code}"), port, stop, got })
    }
    pub fn take(&self) -> Option<String> {
        self.got.try_recv().ok()
    }
}
impl Drop for Setup {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

fn home_address() -> Option<IpAddr> {
    let u = UdpSocket::bind("0.0.0.0:0").ok()?;
    // Sends nothing: it only asks which way such a message would go.
    u.connect("192.0.2.1:9").ok()?;
    u.local_addr().ok().map(|a| a.ip()).filter(|i| !i.is_unspecified())
}

fn answer(mut c: TcpStream, code: &str, tx: &Sender<String>) -> Option<()> {
    c.set_nonblocking(false).ok()?;
    c.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    c.set_write_timeout(Some(Duration::from_secs(5))).ok()?;
    let end = Instant::now() + Duration::from_secs(5);
    let mut all = vec![];
    let mut b = [0; 4096];
    let (head, body) = loop {
        let n = c.read(&mut b).ok()?;
        all.extend_from_slice(&b[..n]);
        if n == 0 || all.len() > 40_000 || Instant::now() > end {
            return None;
        }
        let Some(i) = all.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
        let head = String::from_utf8_lossy(&all[..i]).to_string();
        let long = head.lines().filter_map(|l| l.split_once(':')).find(|l| l.0.eq_ignore_ascii_case("content-length")).and_then(|l| l.1.trim().parse::<usize>().ok()).unwrap_or(0);
        if all.len() >= i + 4 + long.min(40_000) {
            break (head, String::from_utf8_lossy(&all[i + 4..]).to_string());
        }
    };
    let mut first = head.split_whitespace();
    let (how, path) = (first.next()?, first.next()?);
    let right = path.trim_matches('/').split('?').next()?.eq_ignore_ascii_case(code);
    let post = right && how == "POST";
    let (status, page) = match (right, how) {
        (true, "POST") => ("200 OK", PAGE.replace("<!--MARK-->", SENT)),
        (true, _) => ("200 OK", PAGE.to_string()),
        _ => ("404 Not Found", "Not found. Type the address exactly as the TV shows it.".to_string()),
    };
    let sent = post.then(|| tx.send(body)).and_then(Result::ok);
    let _ = write!(c, "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{page}", page.len());
    let _ = c.shutdown(std::net::Shutdown::Write);
    sent
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_sends_a_link() {
        let s = Setup::start("QWER", || {}).unwrap();
        let ask = |t: &str| {
            let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
            c.write_all(t.as_bytes()).unwrap();
            let mut r = String::new();
            c.read_to_string(&mut r).unwrap();
            r
        };
        assert!(ask("GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
        assert!(ask("POST /ABCD HTTP/1.1\r\nContent-Length: 6\r\n\r\nlist=x").starts_with("HTTP/1.1 404"));
        assert!(s.take().is_none());
        assert!(ask("GET /qwer HTTP/1.1\r\n\r\n").contains("Send to the TV"));
        assert!(ask("POST /QWER HTTP/1.1\r\nContent-Length: 19\r\n\r\nlist=http%3A%2F%2Fa").contains("Look at the TV"));
        assert_eq!(s.take().as_deref(), Some("list=http%3A%2F%2Fa"));
    }
}
