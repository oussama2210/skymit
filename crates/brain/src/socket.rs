//! A connection to a cloud service that both sides use at any time.

use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use tungstenite::handshake::client::Request;
use tungstenite::http::{StatusCode, Uri};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{HandshakeError, WebSocket};

const CONNECT_LIMIT: Duration = Duration::from_secs(8);

pub type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

/// Why there is no connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoSocket {
    Unreachable,
    Refused(StatusCode),
}

/// Reading and writing never wait on the connection that comes back.
pub fn open(request: Request) -> Result<Socket, NoSocket> {
    let stream = connect(request.uri()).ok_or(NoSocket::Unreachable)?;
    let (socket, _) = tungstenite::client_tls(request, stream).map_err(|error| match error {
        HandshakeError::Failure(tungstenite::Error::Http(answer)) => {
            NoSocket::Refused(answer.status())
        }
        _ => NoSocket::Unreachable,
    })?;
    let stream = match socket.get_ref() {
        MaybeTlsStream::Plain(stream) => stream,
        MaybeTlsStream::NativeTls(stream) => stream.get_ref(),
        _ => return Err(NoSocket::Unreachable),
    };
    stream
        .set_nonblocking(true)
        .map_err(|_| NoSocket::Unreachable)?;
    Ok(socket)
}

/// "Not now" is no error for a connection that does not wait.
pub fn is_not_now(error: &tungstenite::Error) -> bool {
    matches!(error, tungstenite::Error::Io(error) if error.kind() == ErrorKind::WouldBlock)
}

pub fn connect(uri: &Uri) -> Option<TcpStream> {
    let default = if uri.scheme_str() == Some("ws") {
        80
    } else {
        443
    };
    let place = (uri.host()?, uri.port_u16().unwrap_or(default));
    let stream = place
        .to_socket_addrs()
        .ok()?
        .find_map(|place| TcpStream::connect_timeout(&place, CONNECT_LIMIT).ok())?;
    stream.set_nodelay(true).ok()?;
    // For the first messages, which wait for each other.
    stream.set_read_timeout(Some(CONNECT_LIMIT)).ok()?;
    stream.set_write_timeout(Some(CONNECT_LIMIT)).ok()?;
    Some(stream)
}
