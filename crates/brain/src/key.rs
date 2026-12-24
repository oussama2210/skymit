//! Asks a service whether it takes a key. The question contains nothing else.

use std::io::{Read, Write};

use native_tls::TlsConnector;
use skymitt_core::PrivateText;
use tungstenite::http::{HeaderValue, Uri};

use crate::socket;

/// Much more than any of the answers. The rest does not matter.
const LONGEST_ANSWER: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyOf {
    Gemini,
    Deepgram,
    ElevenLabs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCheck {
    Works,
    Wrong,
    /// No answer, or one that does not say it. The key may still be right.
    Unknown,
}

impl KeyOf {
    /// A page that costs nothing and changes nothing.
    fn page(self) -> &'static str {
        match self {
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1",
            Self::Deepgram => "https://api.eu.deepgram.com/v1/auth/token",
            Self::ElevenLabs => "https://api.elevenlabs.io/v1/user",
        }
    }

    /// Never in the address, because addresses end up in messages and logs.
    fn header(self, key: &PrivateText) -> String {
        let key = key.expose();
        match self {
            Self::Gemini => format!("x-goog-api-key: {key}"),
            Self::Deepgram => format!("Authorization: Token {key}"),
            Self::ElevenLabs => format!("xi-api-key: {key}"),
        }
    }

    /// Only a clear no is a no. A key can also be limited, used up or blocked for
    /// some time.
    fn judge(self, status: u16, words: &str) -> KeyCheck {
        let is_wrong = match self {
            Self::Gemini => words.contains("API_KEY_INVALID"),
            Self::Deepgram => status == 401,
            Self::ElevenLabs => words.contains("invalid_api_key"),
        };
        match status {
            200..=299 => KeyCheck::Works,
            400..=499 if is_wrong => KeyCheck::Wrong,
            _ => KeyCheck::Unknown,
        }
    }
}

/// Takes up to some seconds.
pub fn check_key(service: KeyOf, key: &PrivateText) -> KeyCheck {
    // A line end in it would begin another header.
    if HeaderValue::from_str(key.expose()).is_err() {
        return KeyCheck::Wrong;
    }
    let answer =
        connect(service.page()).and_then(|(stream, page)| ask(stream, &page, &service.header(key)));
    answer.map_or(KeyCheck::Unknown, |(status, words)| {
        service.judge(status, &words)
    })
}

fn connect(page: &'static str) -> Option<(impl Read + Write, Uri)> {
    let page = Uri::from_static(page);
    let stream = socket::connect(&page)?;
    let stream = TlsConnector::new()
        .ok()?
        .connect(page.host()?, stream)
        .ok()?;
    Some((stream, page))
}

fn ask(mut stream: impl Read + Write, page: &Uri, header: &str) -> Option<(u16, String)> {
    let question = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\n{header}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
        page.path_and_query()?,
        page.host()?,
    );
    stream.write_all(question.as_bytes()).ok()?;
    stream.flush().ok()?;
    let mut answer = Vec::new();
    // Some servers close the connection without a goodbye. What came counts.
    let _ = stream.take(LONGEST_ANSWER).read_to_end(&mut answer);
    let answer = String::from_utf8_lossy(&answer).into_owned();
    let status = answer.strip_prefix("HTTP/1.")?.get(2..5)?.parse().ok()?;
    Some((status, answer))
}

#[cfg(test)]
mod tests {
    use std::io::{self, Cursor};

    use super::*;

    struct Pretend {
        answer: Cursor<&'static str>,
        question: Vec<u8>,
    }

    impl Read for Pretend {
        fn read(&mut self, space: &mut [u8]) -> io::Result<usize> {
            self.answer.read(space)
        }
    }

    impl Write for Pretend {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.question.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_question_has_the_key_only_in_a_header() {
        let mut stream = Pretend {
            answer: Cursor::new("HTTP/1.1 200 OK\r\n\r\n{}"),
            question: Vec::new(),
        };
        let page = Uri::from_static(KeyOf::Gemini.page());
        let header = KeyOf::Gemini.header(&PrivateText::new("made-up"));
        let (status, _) = ask(&mut stream, &page, &header).expect("an answer");
        assert_eq!(status, 200);
        let question = String::from_utf8(stream.question).expect("text");
        let mut lines = question.lines();
        assert_eq!(lines.next(), Some("GET /v1beta/models?pageSize=1 HTTP/1.1"));
        assert!(lines.any(|line| line == "x-goog-api-key: made-up"));
        assert!(question.ends_with("\r\n\r\n"));
    }

    #[test]
    fn something_that_is_no_answer_says_nothing() {
        for answer in ["", "HTTP/1.1", "SSH-2.0", "HTTP/1.1 abc"] {
            let stream = Pretend {
                answer: Cursor::new(answer),
                question: Vec::new(),
            };
            let page = Uri::from_static(KeyOf::Deepgram.page());
            assert_eq!(ask(stream, &page, "a: b"), None, "{answer}");
        }
    }

    #[test]
    fn only_a_clear_no_is_a_wrong_key() {
        use KeyCheck::{Unknown, Works, Wrong};
        use KeyOf::{Deepgram, ElevenLabs, Gemini};

        for (service, status, words, check) in [
            (Gemini, 200, "{}", Works),
            (Gemini, 400, "\"reason\": \"API_KEY_INVALID\"", Wrong),
            // The key is right, but there is a limit.
            (Gemini, 429, "RESOURCE_EXHAUSTED", Unknown),
            (Gemini, 403, "PERMISSION_DENIED", Unknown),
            (Deepgram, 200, "{}", Works),
            (Deepgram, 401, "", Wrong),
            (ElevenLabs, 401, "\"status\":\"invalid_api_key\"", Wrong),
            // It may speak, but not read the account.
            (
                ElevenLabs,
                401,
                "\"status\":\"missing_permissions\"",
                Unknown,
            ),
            (ElevenLabs, 503, "", Unknown),
        ] {
            assert_eq!(service.judge(status, words), check, "{service:?} {status}");
        }
    }

    #[test]
    fn a_key_cannot_bring_a_header_of_its_own() {
        let key = PrivateText::new("one\r\nHost: two");
        assert_eq!(check_key(KeyOf::Gemini, &key), KeyCheck::Wrong);
    }

    #[test]
    #[ignore = "asks the real services, with a made-up key"]
    fn the_real_services_know_a_wrong_key() {
        let key = PrivateText::new("made-up");
        for service in [KeyOf::Gemini, KeyOf::Deepgram, KeyOf::ElevenLabs] {
            assert_eq!(check_key(service, &key), KeyCheck::Wrong, "{service:?}");
        }
    }
}
