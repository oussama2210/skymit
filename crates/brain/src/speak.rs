//! Turns text into speech with a cloud service, for models without a voice.

use std::thread;
use std::time::{Duration, Instant};

use data_encoding::BASE64;
use serde_json::{Value, json};
use skymitt_core::PrivateText;
use tungstenite::Message;
use tungstenite::client::IntoClientRequest;
use tungstenite::http::{HeaderValue, StatusCode};

use crate::mind::VOICE_RATE;
use crate::socket::{self, NoSocket, Socket};

const SERVER: &str = "wss://api.elevenlabs.io";
/// The fastest one for this kind of connection. It speaks French and English.
const MODEL: &str = "eleven_flash_v2_5";
/// The voice in the examples of the service. Voices from its library do not work
/// with a free account.
const VOICE: &str = "Xb7hH8MSUJpSbSDYk0k2";
/// How long the service keeps a connection without words, in seconds. Its limit.
const PATIENCE: u64 = 180;
/// We give it up earlier.
const LIFE: Duration = Duration::from_secs(150);
/// Nothing came for so long.
const QUIET_LIMIT: Duration = Duration::from_secs(8);
const GLANCE: Duration = Duration::from_millis(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SpeakError {
    #[error("the voice service cannot be reached")]
    NoConnection,
    #[error("the voice service did not accept the key. Save it again: skymitt set-key elevenlabs")]
    WrongKey,
    #[error("the ElevenLabs account has no characters left")]
    NoQuota,
    #[error("the voice service ended the connection")]
    Ended,
}

/// ElevenLabs.
#[derive(Debug)]
pub struct ElevenLabs {
    key: PrivateText,
    server: String,
    voice: String,
    ready: Option<Ready>,
}

/// A connection for one text.
#[derive(Debug)]
struct Ready {
    socket: Socket,
    since: Instant,
}

impl ElevenLabs {
    /// `voice` is the id of a voice in the account of the user.
    pub fn new(key: PrivateText, voice: Option<String>) -> Self {
        Self::at(SERVER.to_owned(), key, voice)
    }

    /// Talks to a pretend service on this computer, for tests without a key.
    pub fn pretend(port: u16) -> Self {
        let server = format!("ws://127.0.0.1:{port}");
        Self::at(server, PrivateText::new("pretend"), None)
    }

    fn at(server: String, key: PrivateText, voice: Option<String>) -> Self {
        // It becomes a part of the address.
        let voice = voice.filter(|id| id.bytes().all(|byte| byte.is_ascii_alphanumeric()));
        Self {
            key,
            server,
            voice: voice.unwrap_or_else(|| VOICE.to_owned()),
            ready: None,
        }
    }

    /// Connects early, so that the first word comes sooner. Costs nothing.
    pub fn get_ready(&mut self) -> Result<(), SpeakError> {
        if self.ready.as_ref().is_none_or(|r| r.since.elapsed() > LIFE) {
            self.ready = Some(self.connect()?);
        }
        Ok(())
    }

    fn connect(&self) -> Result<Ready, SpeakError> {
        let address = format!(
            "{}/v1/text-to-speech/{}/stream-input?model_id={MODEL}&output_format=pcm_{VOICE_RATE}\
             &inactivity_timeout={PATIENCE}",
            self.server, self.voice
        );
        let mut request = address
            .into_client_request()
            .map_err(|_| SpeakError::NoConnection)?;
        let mut key = HeaderValue::from_str(self.key.expose()).map_err(|_| SpeakError::WrongKey)?;
        key.set_sensitive(true);
        request.headers_mut().insert("xi-api-key", key);
        let socket = socket::open(request).map_err(|why| match why {
            NoSocket::Refused(StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
                SpeakError::WrongKey
            }
            NoSocket::Refused(StatusCode::PAYMENT_REQUIRED | StatusCode::TOO_MANY_REQUESTS) => {
                SpeakError::NoQuota
            }
            _ => SpeakError::NoConnection,
        })?;
        Ok(Ready {
            socket,
            since: Instant::now(),
        })
    }

    /// Says these words. `play` gets the sound as soon as a part is there, as
    /// [`VOICE_RATE`] samples a second of 16 bits, and says no to end it.
    pub fn say(
        &mut self,
        words: &str,
        play: &mut dyn FnMut(Vec<u8>) -> bool,
    ) -> Result<(), SpeakError> {
        let early = self.ready.take().filter(|r| r.since.elapsed() < LIFE);
        let mut has_played = false;
        let mut note = |sound: Vec<u8>| {
            has_played |= !sound.is_empty();
            play(sound)
        };
        if let Some(ready) = early {
            match speak(ready.socket, words, &mut note) {
                // The service may have closed it in the meantime.
                Err(SpeakError::Ended) if !has_played => {}
                result => return result,
            }
        }
        speak(self.connect()?.socket, words, play)
    }
}

fn speak(
    mut socket: Socket,
    words: &str,
    play: &mut dyn FnMut(Vec<u8>) -> bool,
) -> Result<(), SpeakError> {
    // The first message has no words, and the empty one is the end.
    for text in [" ", &format!("{} ", words.trim()), ""] {
        send(&mut socket, &json!({"text": text}))?;
    }
    let mut heard_at = Instant::now();
    loop {
        // To notice that the user wants silence.
        if !play(Vec::new()) {
            break;
        }
        let message = match socket.read() {
            Ok(Message::Text(text)) => serde_json::from_str::<Value>(&text),
            Ok(Message::Close(_)) => return Err(SpeakError::Ended),
            Ok(_) => continue,
            Err(error) if socket::is_not_now(&error) => {
                if heard_at.elapsed() > QUIET_LIMIT {
                    return Err(SpeakError::Ended);
                }
                thread::sleep(GLANCE);
                continue;
            }
            Err(_) => return Err(SpeakError::Ended),
        };
        let Ok(message) = message else {
            continue;
        };
        heard_at = Instant::now();
        if let Some(why) = problem(&message) {
            return Err(why);
        }
        if let Some(sound) = message["audio"].as_str() {
            // Damaged sound is left out.
            play(BASE64.decode(sound.as_bytes()).unwrap_or_default());
        }
        if message["isFinal"] == true {
            break;
        }
    }
    // Politeness only. Closing the connection ends it too.
    let _ = socket.close(None);
    let _ = socket.flush();
    Ok(())
}

/// The documentation does not say what an error looks like, so this looks for the
/// words that matter. The text itself is never shown.
fn problem(message: &Value) -> Option<SpeakError> {
    let error = message.get("error").filter(|error| !error.is_null())?;
    let text = format!("{error} {}", message["message"]).to_lowercase();
    Some(if text.contains("quota") || text.contains("credits") {
        SpeakError::NoQuota
    } else if text.contains("api_key") || text.contains("api key") {
        SpeakError::WrongKey
    } else {
        SpeakError::Ended
    })
}

fn send(socket: &mut Socket, message: &Value) -> Result<(), SpeakError> {
    let start = Instant::now();
    let mut result = socket.send(Message::text(message.to_string()));
    while let Err(error) = result {
        if !socket::is_not_now(&error) || start.elapsed() > QUIET_LIMIT {
            return Err(SpeakError::Ended);
        }
        thread::sleep(GLANCE);
        result = socket.flush();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::mpsc::{self, Receiver};

    use tungstenite::handshake::server::{ErrorResponse, Request, Response};

    use super::*;

    /// Plays the service. Each connection gets one of the lists of answers after
    /// the end of the words. Returns the words of each.
    fn service(answers: Vec<Vec<Value>>) -> (ElevenLabs, Receiver<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("a port").port();
        let (sender, words) = mpsc::channel();
        thread::spawn(move || {
            for answers in answers {
                let (stream, _) = listener.accept().expect("a call");
                let check = |request: &Request, answer: Response| {
                    let address = request.uri().to_string();
                    assert!(address.contains("output_format=pcm_24000"), "{address}");
                    assert!(!address.contains("right"), "the key is in the address");
                    if request.headers()["xi-api-key"] == "right" {
                        return Ok(answer);
                    }
                    let mut no = ErrorResponse::new(None);
                    *no.status_mut() = StatusCode::UNAUTHORIZED;
                    Err(no)
                };
                let Ok(mut socket) = tungstenite::accept_hdr(stream, check) else {
                    continue;
                };
                let mut heard = Vec::new();
                while let Ok(Message::Text(text)) = socket.read() {
                    let text = serde_json::from_str::<Value>(&text).expect("a message");
                    let text = text["text"].as_str().expect("a text").to_owned();
                    if text.is_empty() {
                        break;
                    }
                    heard.push(text);
                }
                let _ = sender.send(heard);
                for answer in answers {
                    let _ = socket.send(Message::text(answer.to_string()));
                }
            }
        });
        let server = format!("ws://127.0.0.1:{port}");
        let service = ElevenLabs::at(server, PrivateText::new("right"), None);
        (service, words)
    }

    fn sound(bytes: &[u8]) -> Value {
        json!({"audio": BASE64.encode(bytes), "alignment": null})
    }

    fn end() -> Value {
        json!({"audio": null, "isFinal": true})
    }

    #[test]
    fn it_turns_words_into_sound() {
        let (mut service, words) = service(vec![vec![sound(&[1, 2]), sound(&[3, 4]), end()]]);
        service.get_ready().expect("a connection");
        let mut played = Vec::new();
        let said = service.say("It is 408.", &mut |sound| {
            played.extend(sound);
            true
        });
        assert_eq!(said, Ok(()));
        assert_eq!(played, [1, 2, 3, 4]);
        assert_eq!(words.recv().expect("words"), [" ", "It is 408. "]);
    }

    #[test]
    fn an_early_connection_that_was_closed_is_no_problem() {
        let (mut service, words) = service(vec![vec![], vec![sound(&[7, 7]), end()]]);
        service.get_ready().expect("a connection");
        let mut played = Vec::new();
        let said = service.say("Hello.", &mut |sound| {
            played.extend(sound);
            true
        });
        assert_eq!((said, played), (Ok(()), vec![7, 7]));
        assert_eq!(words.iter().take(2).count(), 2);
    }

    #[test]
    fn the_user_can_end_it() {
        let (mut service, _words) = service(vec![vec![sound(&[1, 1])]]);
        let mut left = 3;
        let said = service.say("A long story.", &mut |_| {
            left -= 1;
            left > 0
        });
        assert_eq!(said, Ok(()));
    }

    #[test]
    fn problems_have_a_name() {
        let (mut wrong, _words) = service(vec![vec![]]);
        wrong.key = PrivateText::new("wrong");
        assert_eq!(wrong.get_ready(), Err(SpeakError::WrongKey));
        assert!(
            !format!("{wrong:?}").contains("wrong"),
            "never show the key"
        );

        let empty =
            json!({"error": "quota_exceeded", "message": "Text of the service", "code": 1008});
        let (mut service, _words) = service(vec![vec![empty]]);
        assert_eq!(
            service.say("Hello.", &mut |_| true),
            Err(SpeakError::NoQuota)
        );
    }

    #[test]
    fn a_voice_cannot_change_the_address() {
        let key = || PrivateText::new("right");
        let odd = ElevenLabs::new(key(), Some("../../v1/user?a=".to_owned()));
        assert_eq!(odd.voice, VOICE);
        assert_eq!(
            ElevenLabs::new(key(), Some("abc123".to_owned())).voice,
            "abc123"
        );
    }
}
