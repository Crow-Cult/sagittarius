//! Encrypted, authenticated sessions over TCP (D-75).
//!
//! Handshake: Noise `XX_25519_ChaChaPoly_BLAKE2s` with the protocol context
//! in the prologue. The responder's second message and the initiator's third
//! carry an [`Identity`], encrypted, which binds each side's Noise static key
//! to a validator. After the handshake each direction is a stream of Noise
//! messages, `u16 length ‖ ciphertext`, numbered by an implicit nonce; their
//! plaintexts concatenate into the frame stream of [`crate::frame`].
//!
//! Reads and writes use separate halves and separate nonces (Noise's
//! stateless transport mode), so a slow reader never blocks a writer.

use std::fmt;
use std::sync::Arc;

use sagittarius_types::{ConsensusMsg, ProtocolContext, ValidatorId, ValidatorSet};
use snow::{Builder, HandshakeState, StatelessTransportState};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

use crate::frame::{Decoder, FrameError, FrameLimits};
use crate::identity::{Identity, IdentityError, prologue};

pub const NOISE_PARAMS: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
const MAX_MESSAGE: usize = 65_535;
const TAG: usize = 16;
/// Plaintext bytes per Noise transport message.
pub const CHUNK: usize = MAX_MESSAGE - TAG;

/// A node's X25519 Noise static key pair. Distinct from its consensus key.
#[derive(Clone)]
pub struct NoiseKeys {
    pub private: [u8; 32],
    pub public: [u8; 32],
}

impl fmt::Debug for NoiseKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NoiseKeys")
            .field("public", &self.public)
            .finish_non_exhaustive()
    }
}

impl NoiseKeys {
    /// A fresh key pair from the operating system's randomness.
    ///
    /// # Errors
    ///
    /// If Noise cannot produce a key pair (no randomness available).
    pub fn generate() -> Result<Self, ChannelError> {
        let pair = Builder::new(params()).generate_keypair().map_err(noise)?;
        let private = pair
            .private
            .as_slice()
            .try_into()
            .map_err(|_| ChannelError::Noise("key length".into()))?;
        let public = pair
            .public
            .as_slice()
            .try_into()
            .map_err(|_| ChannelError::Noise("key length".into()))?;
        Ok(Self { private, public })
    }
}

#[derive(Debug)]
pub enum ChannelError {
    Io(std::io::Error),
    Noise(String),
    Identity(IdentityError),
    Frame(FrameError),
    /// The authenticated validator is not the one expected (or allowed).
    WrongPeer(ValidatorId),
    /// The handshake message lacked the identity payload.
    MissingIdentity,
}

impl fmt::Display for ChannelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "i/o: {e}"),
            Self::Noise(e) => write!(f, "noise: {e}"),
            Self::Identity(e) => write!(f, "identity: {e}"),
            Self::Frame(e) => write!(f, "frame: {e}"),
            Self::WrongPeer(id) => write!(f, "unexpected peer {id}"),
            Self::MissingIdentity => write!(f, "handshake without identity"),
        }
    }
}

impl std::error::Error for ChannelError {}

impl From<std::io::Error> for ChannelError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

#[allow(clippy::needless_pass_by_value)] // used as `map_err(noise)`
fn noise(e: snow::Error) -> ChannelError {
    ChannelError::Noise(e.to_string())
}

fn params() -> snow::params::NoiseParams {
    NOISE_PARAMS.parse().expect("valid Noise parameters")
}

/// What both sides need to run a handshake.
#[derive(Clone)]
pub struct Local {
    pub context: ProtocolContext,
    pub set: ValidatorSet,
    pub keys: NoiseKeys,
    /// This node's identity, signed once at start-up.
    pub identity: Identity,
    pub limits: FrameLimits,
}

async fn write_raw(w: &mut (impl AsyncWriteExt + Unpin), msg: &[u8]) -> Result<(), ChannelError> {
    let len = u16::try_from(msg.len()).map_err(|_| ChannelError::Noise("oversized".into()))?;
    w.write_all(&len.to_be_bytes()).await?;
    w.write_all(msg).await?;
    Ok(())
}

async fn read_raw(
    r: &mut (impl AsyncReadExt + Unpin),
    buf: &mut [u8],
) -> Result<usize, ChannelError> {
    let mut len = [0u8; 2];
    r.read_exact(&mut len).await?;
    let len = usize::from(u16::from_be_bytes(len));
    r.read_exact(&mut buf[..len]).await?;
    Ok(len)
}

fn builder<'a>(local: &'a Local, prologue: &'a [u8]) -> Result<Builder<'a>, ChannelError> {
    Builder::new(params())
        .local_private_key(&local.keys.private)
        .and_then(|b| b.prologue(prologue))
        .map_err(noise)
}

fn remote_identity(
    hs: &HandshakeState,
    payload: &[u8],
    local: &Local,
) -> Result<ValidatorId, ChannelError> {
    let identity = Identity::from_bytes(payload).map_err(|_| ChannelError::MissingIdentity)?;
    let key: [u8; 32] = hs
        .get_remote_static()
        .and_then(|k| k.try_into().ok())
        .ok_or(ChannelError::MissingIdentity)?;
    identity
        .verify(&local.context, &key, &local.set)
        .map_err(ChannelError::Identity)
}

/// Dials side of the handshake. Fails unless the peer proves to be
/// `expect`.
///
/// # Errors
///
/// On I/O failure, a Noise failure (wrong chain, tampering), or an
/// identity that is not `expect`.
pub async fn initiate(
    mut stream: TcpStream,
    local: &Local,
    expect: ValidatorId,
) -> Result<Session, ChannelError> {
    let prologue = prologue(&local.context);
    let mut hs = builder(local, &prologue)?
        .build_initiator()
        .map_err(noise)?;
    let mut msg = vec![0u8; MAX_MESSAGE];
    let mut payload = vec![0u8; MAX_MESSAGE];
    let n = hs.write_message(&[], &mut msg).map_err(noise)?;
    write_raw(&mut stream, &msg[..n]).await?;
    let n = read_raw(&mut stream, &mut msg).await?;
    let p = hs.read_message(&msg[..n], &mut payload).map_err(noise)?;
    let peer = remote_identity(&hs, &payload[..p], local)?;
    if peer != expect {
        return Err(ChannelError::WrongPeer(peer));
    }
    let n = hs
        .write_message(&local.identity.to_bytes(), &mut msg)
        .map_err(noise)?;
    write_raw(&mut stream, &msg[..n]).await?;
    Session::new(stream, hs, peer, local)
}

/// Accepting side of the handshake: learns which validator connected.
///
/// # Errors
///
/// As [`initiate`]; the caller decides whether that validator may dial.
pub async fn respond(mut stream: TcpStream, local: &Local) -> Result<Session, ChannelError> {
    let prologue = prologue(&local.context);
    let mut hs = builder(local, &prologue)?
        .build_responder()
        .map_err(noise)?;
    let mut msg = vec![0u8; MAX_MESSAGE];
    let mut payload = vec![0u8; MAX_MESSAGE];
    let n = read_raw(&mut stream, &mut msg).await?;
    hs.read_message(&msg[..n], &mut payload).map_err(noise)?;
    let n = hs
        .write_message(&local.identity.to_bytes(), &mut msg)
        .map_err(noise)?;
    write_raw(&mut stream, &msg[..n]).await?;
    let n = read_raw(&mut stream, &mut msg).await?;
    let p = hs.read_message(&msg[..n], &mut payload).map_err(noise)?;
    let peer = remote_identity(&hs, &payload[..p], local)?;
    Session::new(stream, hs, peer, local)
}

/// An established session with an authenticated validator.
pub struct Session {
    pub peer: ValidatorId,
    pub reader: Reader,
    pub writer: Writer,
}

impl Session {
    fn new(
        stream: TcpStream,
        hs: HandshakeState,
        peer: ValidatorId,
        local: &Local,
    ) -> Result<Self, ChannelError> {
        let state = Arc::new(hs.into_stateless_transport_mode().map_err(noise)?);
        let (read, write) = stream.into_split();
        Ok(Self {
            peer,
            reader: Reader {
                half: read,
                state: Arc::clone(&state),
                nonce: 0,
                decoder: Decoder::new(local.limits),
                cipher: vec![0u8; MAX_MESSAGE],
                plain: vec![0u8; MAX_MESSAGE],
            },
            writer: Writer {
                half: write,
                state,
                nonce: 0,
                cipher: vec![0u8; MAX_MESSAGE],
            },
        })
    }
}

/// The receiving half: decrypts and yields whole messages.
pub struct Reader {
    half: OwnedReadHalf,
    state: Arc<StatelessTransportState>,
    nonce: u64,
    decoder: Decoder,
    cipher: Vec<u8>,
    plain: Vec<u8>,
}

impl Reader {
    /// The next message from the peer.
    ///
    /// # Errors
    ///
    /// On I/O failure or end of stream, a ciphertext that does not
    /// authenticate, or a frame that breaks its cap or does not decode.
    pub async fn next(&mut self) -> Result<ConsensusMsg, ChannelError> {
        loop {
            if let Some(msg) = self.decoder.next_frame().map_err(ChannelError::Frame)? {
                return Ok(msg);
            }
            let n = read_raw(&mut self.half, &mut self.cipher).await?;
            let p = self
                .state
                .read_message(self.nonce, &self.cipher[..n], &mut self.plain)
                .map_err(noise)?;
            self.nonce += 1;
            self.decoder.push(&self.plain[..p]);
        }
    }
}

/// The sending half: encrypts frames in Noise-sized chunks.
pub struct Writer {
    half: OwnedWriteHalf,
    state: Arc<StatelessTransportState>,
    nonce: u64,
    cipher: Vec<u8>,
}

impl Writer {
    /// Sends one encoded frame (see [`crate::frame::encode`]).
    ///
    /// # Errors
    ///
    /// On I/O failure; the frame may then be partly sent and is lost.
    pub async fn send(&mut self, frame: &[u8]) -> Result<(), ChannelError> {
        for chunk in frame.chunks(CHUNK) {
            let n = self
                .state
                .write_message(self.nonce, chunk, &mut self.cipher)
                .map_err(noise)?;
            self.nonce += 1;
            write_raw(&mut self.half, &self.cipher[..n]).await?;
        }
        self.half.flush().await?;
        Ok(())
    }
}
