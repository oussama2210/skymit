//! Turns speech into text with a cloud service.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::Value;
use skymitt_core::PrivateText;
use tungstenite::Message;
use tungstenite::client::IntoClientRequest;
use tungstenite::http::{HeaderValue, StatusCode};

use crate::socket::{self, NoSocket, Socket};

/// In Europe. The other server is `api.deepgram.com`.
const SERVER: &str = "wss://api.eu.deepgram.com";
const GLANCE: Duration = Duration::from_millis(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HearError {
    #[error("the speech service cannot be reached")]
    NoConnection,
    #[error("the speech service did not accept the key. Save it again: skymitt set-key")]
    WrongKey,
    #[error("the speech service ended the connection")]
    Ended,
    #[error("the microphone stopped")]
    NoSound,
}

/// How long to wait for the user.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    /// Until the first word.
    pub silence: Duration,
    /// Until the end of the sentence.
    pub total: Duration,
}

/// A service that understands speech and notices the end of a sentence.
pub trait Ears {
    /// Listens to one sentence. `None` if nobody spoke, or if `go_on` said no.
    /// `go_on` gets the words so far. `terms` are names that may come up.
    ///
    /// The sound is 16 bit, one channel, 16,000 samples a second.
    fn hear(
        &self,
        sound: &Receiver<Vec<u8>>,
        terms: &[String],
        patience: Patience,
        go_on: &mut dyn FnMut(&str) -> bool,
    ) -> Result<Option<String>, HearError>;
}

/// Deepgram Flux Multilingual.
#[derive(Debug)]
pub struct Deepgram {
    key: PrivateText,
    server: String,
}

impl Deepgram {
    pub fn new(key: PrivateText) -> Self {
        Self {
            key,
            server: SERVER.to_owned(),
        }
    }

    fn connect(&self, terms: &[String]) -> Result<Socket, HearError> {
        let mut request = address(&self.server, terms)
            .into_client_request()
            .map_err(|_| HearError::NoConnection)?;
        let mut key = HeaderValue::from_str(&format!("Token {}", self.key.expose()))
            .map_err(|_| HearError::WrongKey)?;
        key.set_sensitive(true);
        request.headers_mut().insert("Authorization", key);

        socket::open(request).map_err(|why| match why {
            NoSocket::Refused(StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
                HearError::WrongKey
            }
            _ => HearError::NoConnection,
        })
    }
}

impl Ears for Deepgram {
    fn hear(
        &self,
        sound: &Receiver<Vec<u8>>,
        terms: &[String],
        patience: Patience,
        go_on: &mut dyn FnMut(&str) -> bool,
    ) -> Result<Option<String>, HearError> {
        let mut socket = self.connect(terms)?;
        let start = Instant::now();
        let mut words = String::new();
        let result = loop {
            if !go_on(&words) || (words.is_empty() && start.elapsed() > patience.silence) {
                break Ok(None);
            }
            if start.elapsed() > patience.total {
                break Ok(Some(words));
            }
            match sound.recv_timeout(GLANCE) {
                Ok(first) => {
                    for piece in std::iter::once(first).chain(sound.try_iter()) {
                        done(socket.send(Message::binary(piece)))?;
                    }
                }
                Err(RecvTimeoutError::Timeout) => done(socket.flush())?,
                Err(RecvTimeoutError::Disconnected) => break Err(HearError::NoSound),
            }
            if let Some(sentence) = read(&mut socket, &mut words)? {
                break Ok(Some(sentence));
            }
        };
        // Politeness only. Closing the connection ends it too.
        let _ = socket.send(Message::text(r#"{"type":"CloseStream"}"#));
        result
    }
}

/// Reads what has arrived. Returns the sentence once it is complete.
fn read(socket: &mut Socket, words: &mut String) -> Result<Option<String>, HearError> {
    loop {
        let message = match socket.read() {
            Ok(Message::Text(text)) => text,
            Ok(Message::Close(_)) => return Err(HearError::Ended),
            Ok(_) => continue,
            Err(error) => return done(Err(error)).map(|()| None),
        };
        let Ok(message) = serde_json::from_str::<Value>(&message) else {
            continue;
        };
        match message["type"].as_str() {
            Some("TurnInfo") => {
                let heard = message["transcript"].as_str().unwrap_or_default().trim();
                heard.clone_into(words);
                if message["event"] == "EndOfTurn" && !heard.is_empty() {
                    return Ok(Some(heard.to_owned()));
                }
            }
            // Its text may repeat what was said, so it is not passed on.
            Some("Error" | "FatalError") => return Err(HearError::Ended),
            _ => {}
        }
    }
}

/// "Not now" is no error for a connection that does not wait.
fn done(result: tungstenite::Result<()>) -> Result<(), HearError> {
    match result {
        Err(error) if !socket::is_not_now(&error) => Err(HearError::Ended),
        _ => Ok(()),
    }
}

/// `mip_opt_out` keeps the recordings out of training. Never leave it out.
fn address(server: &str, terms: &[String]) -> String {
    let mut address = format!(
        "{server}/v2/listen?model=flux-general-multi&encoding=linear16&sample_rate=16000\
         &mip_opt_out=true&language_hint=en&language_hint=fr"
    );
    for term in terms {
        address.push_str("&keyterm=");
        for byte in term.bytes() {
            if byte.is_ascii_alphanumeric() {
                address.push(byte.into());
            } else {
                address.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    address
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread::{self, JoinHandle};

    use tungstenite::handshake::server::{ErrorResponse, Request, Response};

    use super::*;

    const PATIENCE: Patience = Patience {
        silence: Duration::from_millis(600),
        total: Duration::from_secs(5),
    };

    /// Plays the service on this computer. Returns how much sound it got.
    fn service(answers: &'static [&'static str]) -> (Deepgram, JoinHandle<usize>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("a port").port();
        let thread = thread::spawn(move || {
            let (stream, _) = listener.accept().expect("a call");
            let check = |request: &Request, answer: Response| {
                let query = request.uri().query().unwrap_or_default().to_owned();
                assert!(query.contains("mip_opt_out=true") && query.contains("keyterm=My%20App"));
                if request.headers()["Authorization"] == "Token right" {
                    Ok(answer)
                } else {
                    let mut no = ErrorResponse::new(None);
                    *no.status_mut() = StatusCode::UNAUTHORIZED;
                    Err(no)
                }
            };
            let Ok(mut socket) = tungstenite::accept_hdr(stream, check) else {
                return 0;
            };
            let mut heard = 0;
            let mut answers = answers.iter();
            while let Ok(message) = socket.read() {
                if let Message::Binary(sound) = message {
                    heard += sound.len();
                    if let Some(answer) = answers.next() {
                        socket.send(Message::text(*answer)).expect("sent");
                    }
                }
            }
            heard
        });
        let deepgram = Deepgram {
            key: PrivateText::new("right"),
            server: format!("ws://127.0.0.1:{port}"),
        };
        (deepgram, thread)
    }

    fn sound() -> (mpsc::Sender<Vec<u8>>, Receiver<Vec<u8>>) {
        let (sender, sound) = mpsc::channel();
        for _ in 0..5 {
            sender.send(vec![0; 2560]).expect("sent");
        }
        (sender, sound)
    }

    fn terms() -> [String; 1] {
        ["My App".to_owned()]
    }

    #[test]
    fn it_returns_a_whole_sentence() {
        let (ears, service) = service(&[
            r#"{"type":"Connected"}"#,
            r#"{"type":"TurnInfo","event":"StartOfTurn","transcript":"Ouvre"}"#,
            r#"{"type":"TurnInfo","event":"Update","transcript":"Ouvre Chrome"}"#,
            r#"{"type":"TurnInfo","event":"EndOfTurn","transcript":"Ouvre Chrome, s'il te plaît."}"#,
        ]);
        let (_keep, sound) = sound();
        let mut seen = Vec::new();
        let heard = ears.hear(&sound, &terms(), PATIENCE, &mut |words| {
            seen.push(words.to_owned());
            true
        });
        assert_eq!(heard, Ok(Some("Ouvre Chrome, s'il te plaît.".to_owned())));
        assert_eq!(seen[0], "");
        assert_eq!(service.join().expect("no panic"), 5 * 2560);
    }

    #[test]
    fn silence_a_stop_and_a_wrong_key_give_no_words() {
        let (ears, _service) = service(&[]);
        let (_keep, quiet) = sound();
        assert_eq!(
            ears.hear(&quiet, &terms(), PATIENCE, &mut |_| true),
            Ok(None)
        );

        let (ears, _service) = service(&[]);
        assert_eq!(
            ears.hear(&quiet, &terms(), PATIENCE, &mut |_| false),
            Ok(None)
        );

        let (mut ears, _service) = service(&[]);
        ears.key = PrivateText::new("wrong");
        let heard = ears.hear(&quiet, &terms(), PATIENCE, &mut |_| true);
        assert_eq!(heard, Err(HearError::WrongKey));
        assert!(!format!("{ears:?}").contains("wrong"), "never show the key");
    }
}
