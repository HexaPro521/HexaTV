//! Downloads in pieces, so that a large guide never has to fit into the memory.

pub enum Piece {
    Data(Vec<u8>),
    Done,
    Failed(String),
}

#[cfg(not(target_arch = "wasm32"))]
pub struct Load(std::sync::mpsc::Receiver<Piece>);

#[cfg(not(target_arch = "wasm32"))]
impl Load {
    pub fn start(url: &str, wake: impl Fn() + Send + 'static) -> Load {
        use std::io::Read;
        // A few pieces wait at most: the download goes on as fast as they are read.
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        let url = url.to_string();
        std::thread::spawn(move || {
            let run = || -> Result<(), String> {
                // Fails if it is set already, which is just as good. It lacks only protection against future quantum computers.
                #[allow(deprecated)]
                let _ = rustls::crypto::ring::default_provider().install_default();
                let agent = ureq::Agent::new_with_config(
                    ureq::Agent::config_builder()
                        .user_agent(concat!("HexaTV/", env!("CARGO_PKG_VERSION")))
                        .timeout_connect(Some(std::time::Duration::from_secs(15)))
                        .timeout_recv_response(Some(std::time::Duration::from_secs(60)))
                        .build(),
                );
                // Asks for a compressed answer: some servers cannot send large guides in another way.
                let answer = agent.get(&url).call().map_err(|e| match e {
                    ureq::Error::StatusCode(c) => status(c),
                    ureq::Error::HostNotFound => "This server does not exist. Is the address right?".into(),
                    ureq::Error::Timeout(_) => "The server does not answer.".into(),
                    e => format!("The server cannot be reached ({e})."),
                })?;
                let mut r = answer.into_body().into_reader();
                loop {
                    let mut b = vec![0; 1 << 16];
                    let n = r.read(&mut b).map_err(|_| "The download broke off.".to_string())?;
                    if n == 0 {
                        return Ok(());
                    }
                    b.truncate(n);
                    // Nobody wants it any more.
                    if tx.send(Piece::Data(b)).is_err() {
                        return Ok(());
                    }
                    wake();
                }
            };
            let _ = tx.send(run().map_or_else(Piece::Failed, |_| Piece::Done));
            wake();
        });
        Load(rx)
    }
    pub fn take(&mut self) -> Option<Piece> {
        match self.0.try_recv() {
            Ok(p) => Some(p),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Piece::Failed("The download broke off.".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs the internet: HEXATV_HTTPS is the address of something small.
    #[test]
    fn a_secure_server() {
        let Ok(url) = std::env::var("HEXATV_HTTPS") else { return };
        let mut l = Load::start(&url, || {});
        let mut n = 0;
        loop {
            match l.take() {
                Some(Piece::Data(d)) => n += d.len(),
                Some(Piece::Done) => break,
                Some(Piece::Failed(e)) => panic!("{e}"),
                None => std::thread::sleep(std::time::Duration::from_millis(5)),
            }
        }
        println!("{n} bytes");
        assert!(n > 0);
    }
}

/// What a number from a server means.
pub fn status(code: u16) -> String {
    match code {
        401 | 403 => format!("The server refuses this address (error {code}). Is the subscription still good?"),
        404 | 410 => format!("There is nothing at this address (error {code})."),
        500.. => format!("The server has a problem (error {code}). Try again later."),
        _ => format!("The server answered with error {code}."),
    }
}

#[cfg(target_arch = "wasm32")]
pub struct Load(u32);

#[cfg(target_arch = "wasm32")]
impl Load {
    pub fn start(url: &str, _: impl Fn() + 'static) -> Load {
        Load(crate::web::net_start(url))
    }
    pub fn take(&mut self) -> Option<Piece> {
        if let Some(b) = crate::web::net_take(self.0) {
            return Some(Piece::Data(b));
        }
        let end = crate::web::net_end(self.0)?;
        Some(match end.parse::<u16>() {
            _ if end.is_empty() => Piece::Done,
            Ok(c) => Piece::Failed(status(c)),
            Err(_) => Piece::Failed(end),
        })
    }
}
#[cfg(target_arch = "wasm32")]
impl Drop for Load {
    fn drop(&mut self) {
        crate::web::net_stop(self.0);
    }
}
