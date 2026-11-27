//! Wallet accounts and agent keys (W4, D-209, D-212): the two payload entry
//! kinds of protocol version 4, what each wallet signs, and their checks.
//! The specification is `docs/orderbook.md`, "Wallet accounts and agents".
//!
//! ```text
//! WalletAction     = scheme u8 ‖ address ‖ nonce u64 ‖ action ‖ proof
//! action           = 0x00 Approve ‖ agent [32] ‖ name Bytes | 0x01 Revoke ‖ agent [32]
//!                  | 0x02 Bond ‖ validator [32] ‖ amount u64          (version 5, D-220)
//!                  | 0x03 Unbond ‖ validator [32] ‖ amount u64        (version 5)
//! proof            = r [32] ‖ s [32] ‖ v u8                  (Ethereum)
//!                  | format u8 ‖ signature [64]              (Solana)
//! AgentTransaction = account [32] ‖ agent [32] ‖ approval u64 ‖ nonce u64 ‖ body Bytes ‖ signature [64]
//! ```

use std::fmt::Write as _;

use sagittarius_types::{
    AccountId, Decode, DecodeError, DecodeLimits, Digest, Domain, Encode, Hasher, ProtocolContext,
    PublicKeyBytes, Reader, SignatureBytes, SignatureCheck, SignatureError, ValidatorId,
    WalletVerifier, decode_exact, encode_bytes,
};

/// An agent's approval lasts 30 days by block time (D-209).
pub const AGENT_LIFETIME_MS: u64 = 2_592_000_000;
/// Unexpired agents an account may hold (D-212).
pub const MAX_AGENTS: usize = 8;
/// The longest agent name, in bytes (D-212).
pub const MAX_NAME: usize = 32;
/// What every approval states, in the typed data and the Solana text.
pub const NOTICE: &str = "This key can place and cancel orders for 30 days. It cannot move funds.";
/// Solana's off-chain message signing domain.
pub const OCMS_DOMAIN: &[u8; 16] = b"\xffsolana offchain";

const EIP712_DOMAIN_TYPE: &[u8] = b"EIP712Domain(string name,string version)";
const APPROVE_TYPE: &[u8] =
    b"ApproveAgent(bytes32 chain,uint64 accountNonce,bytes32 agent,string agentName,string notice)";
const REVOKE_TYPE: &[u8] = b"RevokeAgent(bytes32 chain,uint64 accountNonce,bytes32 agent)";
/// EIP-712 `BondStake`'s type (D-220).
pub const BOND_TYPE: &[u8] =
    b"BondStake(bytes32 chain,uint64 accountNonce,bytes32 validator,uint64 amount,string notice)";
/// EIP-712 `UnbondStake`'s type.
pub const UNBOND_TYPE: &[u8] =
    b"UnbondStake(bytes32 chain,uint64 accountNonce,bytes32 validator,uint64 amount)";
/// What every bond states, in the typed data and the Solana text (D-220).
pub const BOND_NOTICE: &str =
    "Bonded funds back this validator. Some or all are burnt if it signs conflicting statements.";

/// Whether `name` may name an agent: 1 to 32 bytes of `A-Z a-z 0-9`, space,
/// `.`, `_` and `-`, so it cannot add a line to the text a wallet shows.
pub fn valid_name(name: &[u8]) -> bool {
    (1..=MAX_NAME).contains(&name.len())
        && name
            .iter()
            .all(|&c| c.is_ascii_alphanumeric() || matches!(c, b' ' | b'.' | b'_' | b'-'))
}

/// The wallet that owns an account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Wallet {
    /// An Ethereum address.
    Ethereum([u8; 20]),
    /// A Solana address: an Ed25519 public key.
    Solana(PublicKeyBytes),
}

impl Wallet {
    pub fn scheme(&self) -> u8 {
        match self {
            Self::Ethereum(_) => 0x01,
            Self::Solana(_) => 0x02,
        }
    }

    pub fn address(&self) -> &[u8] {
        match self {
            Self::Ethereum(a) => a,
            Self::Solana(k) => k.as_bytes(),
        }
    }

    /// `BLAKE3(WalletAccountId, scheme ‖ address)`: never a key account's ID.
    pub fn account(&self, hasher: &impl Hasher) -> AccountId {
        let mut bytes = vec![self.scheme()];
        bytes.extend_from_slice(self.address());
        AccountId::new(hasher.digest(Domain::WalletAccountId, &bytes))
    }
}

impl Encode for Wallet {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(self.scheme());
        out.extend_from_slice(self.address());
    }
}

impl Decode for Wallet {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::decode(reader)? {
            0x01 => Ok(Self::Ethereum(<[u8; 20]>::decode(reader)?)),
            0x02 => Ok(Self::Solana(PublicKeyBytes::decode(reader)?)),
            tag => Err(DecodeError::InvalidTag {
                type_name: "Wallet",
                tag,
            }),
        }
    }
}

/// What a wallet action does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WalletOp {
    Approve {
        agent: PublicKeyBytes,
        /// Checked by [`valid_name`] when decoded.
        name: Vec<u8>,
    },
    Revoke {
        agent: PublicKeyBytes,
    },
    /// Version 5 (D-220): from the wallet account's available bond asset to
    /// `validator`'s bond.
    Bond {
        validator: ValidatorId,
        amount: u64,
    },
    /// Version 5: from `validator`'s bond to its unbonding funds.
    Unbond {
        validator: ValidatorId,
        amount: u64,
    },
}

impl WalletOp {
    /// The agent an approval or revocation names.
    pub fn agent(&self) -> Option<&PublicKeyBytes> {
        match self {
            Self::Approve { agent, .. } | Self::Revoke { agent } => Some(agent),
            Self::Bond { .. } | Self::Unbond { .. } => None,
        }
    }

    /// Bond or Unbond: version 5 only (D-220).
    pub fn is_stake(&self) -> bool {
        matches!(self, Self::Bond { .. } | Self::Unbond { .. })
    }
}

impl Encode for WalletOp {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Approve { agent, name } => {
                out.push(0x00);
                agent.encode(out);
                encode_bytes(name, out);
            }
            Self::Revoke { agent } => {
                out.push(0x01);
                agent.encode(out);
            }
            Self::Bond { validator, amount } => {
                out.push(0x02);
                validator.encode(out);
                amount.encode(out);
            }
            Self::Unbond { validator, amount } => {
                out.push(0x03);
                validator.encode(out);
                amount.encode(out);
            }
        }
    }
}

impl Decode for WalletOp {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match u8::decode(reader)? {
            0x00 => {
                let agent = PublicKeyBytes::decode(reader)?;
                let name = reader.bytes()?.to_vec();
                if !valid_name(&name) {
                    return Err(DecodeError::Invalid("agent name"));
                }
                Ok(Self::Approve { agent, name })
            }
            0x01 => Ok(Self::Revoke {
                agent: PublicKeyBytes::decode(reader)?,
            }),
            0x02 => Ok(Self::Bond {
                validator: ValidatorId::decode(reader)?,
                amount: u64::decode(reader)?,
            }),
            0x03 => Ok(Self::Unbond {
                validator: ValidatorId::decode(reader)?,
                amount: u64::decode(reader)?,
            }),
            tag => Err(DecodeError::InvalidTag {
                type_name: "WalletOp",
                tag,
            }),
        }
    }
}

/// How a Solana wallet signed the canonical text (D-212).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SolanaFormat {
    /// Inside the off-chain message v1 envelope.
    OffchainV1,
    /// The raw UTF-8 text (`signMessage`).
    RawText,
}

/// A wallet's signature, in its own chain's form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proof {
    /// `r ‖ s ‖ v` over the EIP-712 digest.
    Ethereum([u8; 65]),
    Solana {
        format: SolanaFormat,
        signature: SignatureBytes,
    },
}

/// Payload entry kind `0x02`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalletAction {
    pub wallet: Wallet,
    /// The wallet account's next nonce.
    pub nonce: u64,
    pub op: WalletOp,
    pub proof: Proof,
}

impl Encode for WalletAction {
    fn encode(&self, out: &mut Vec<u8>) {
        self.wallet.encode(out);
        self.nonce.encode(out);
        self.op.encode(out);
        match &self.proof {
            Proof::Ethereum(sig) => out.extend_from_slice(sig),
            Proof::Solana { format, signature } => {
                out.push(match format {
                    SolanaFormat::OffchainV1 => 0x00,
                    SolanaFormat::RawText => 0x01,
                });
                signature.encode(out);
            }
        }
    }
}

impl Decode for WalletAction {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let wallet = Wallet::decode(reader)?;
        let nonce = u64::decode(reader)?;
        let op = WalletOp::decode(reader)?;
        let proof = match wallet {
            Wallet::Ethereum(_) => {
                let sig = <[u8; 65]>::decode(reader)?;
                if !matches!(sig[64], 27 | 28) {
                    return Err(DecodeError::Invalid("v is 27 or 28"));
                }
                Proof::Ethereum(sig)
            }
            Wallet::Solana(_) => {
                let format = match u8::decode(reader)? {
                    0x00 => SolanaFormat::OffchainV1,
                    0x01 => SolanaFormat::RawText,
                    tag => {
                        return Err(DecodeError::InvalidTag {
                            type_name: "SolanaFormat",
                            tag,
                        });
                    }
                };
                Proof::Solana {
                    format,
                    signature: SignatureBytes::decode(reader)?,
                }
            }
        };
        Ok(Self {
            wallet,
            nonce,
            op,
            proof,
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(2 * bytes.len()), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// A 32-byte EIP-712 word holding `n`.
fn uint_word(n: u64) -> [u8; 32] {
    let mut word = [0; 32];
    word[24..].copy_from_slice(&n.to_be_bytes());
    word
}

impl WalletAction {
    /// Decodes payload entry bytes after the kind, at most `max` bytes.
    pub fn from_entry(bytes: &[u8], max: u32) -> Result<Self, DecodeError> {
        if bytes.len() > max as usize {
            return Err(DecodeError::Invalid("wallet action exceeds max_tx_bytes"));
        }
        decode_exact(bytes, DecodeLimits::new(max, 0))
    }

    /// The wallet account this action changes.
    pub fn account(&self, hasher: &impl Hasher) -> AccountId {
        self.wallet.account(hasher)
    }

    /// `BLAKE3(WalletAction, context ‖ scheme ‖ address ‖ nonce ‖ action)`.
    pub fn id(&self, hasher: &impl Hasher, context: &ProtocolContext) -> Digest {
        let mut preimage = Vec::new();
        context.encode(&mut preimage);
        self.wallet.encode(&mut preimage);
        self.nonce.encode(&mut preimage);
        self.op.encode(&mut preimage);
        hasher.digest(Domain::WalletAction, &preimage)
    }

    /// The EIP-712 digest an Ethereum wallet signs (D-212): no `chainId` in
    /// the domain, the Sagittarius chain in the message.
    pub fn eip712_digest(
        &self,
        context: &ProtocolContext,
        wallet: &impl WalletVerifier,
    ) -> [u8; 32] {
        let k = |bytes: &[u8]| wallet.keccak256(bytes);
        let mut domain = k(EIP712_DOMAIN_TYPE).to_vec();
        domain.extend(k(b"Sagittarius"));
        domain.extend(k(b"1"));
        let separator = k(&domain);
        let mut message = Vec::with_capacity(6 * 32);
        match &self.op {
            WalletOp::Approve { agent, name } => {
                message.extend(k(APPROVE_TYPE));
                message.extend(context.chain_id().as_bytes());
                message.extend(uint_word(self.nonce));
                message.extend(agent.as_bytes());
                message.extend(k(name));
                message.extend(k(NOTICE.as_bytes()));
            }
            WalletOp::Revoke { agent } => {
                message.extend(k(REVOKE_TYPE));
                message.extend(context.chain_id().as_bytes());
                message.extend(uint_word(self.nonce));
                message.extend(agent.as_bytes());
            }
            WalletOp::Bond { validator, amount } => {
                message.extend(k(BOND_TYPE));
                message.extend(context.chain_id().as_bytes());
                message.extend(uint_word(self.nonce));
                message.extend(validator.as_bytes());
                message.extend(uint_word(*amount));
                message.extend(k(BOND_NOTICE.as_bytes()));
            }
            WalletOp::Unbond { validator, amount } => {
                message.extend(k(UNBOND_TYPE));
                message.extend(context.chain_id().as_bytes());
                message.extend(uint_word(self.nonce));
                message.extend(validator.as_bytes());
                message.extend(uint_word(*amount));
            }
        }
        let mut signed = vec![0x19, 0x01];
        signed.extend(separator);
        signed.extend(k(&message));
        k(&signed)
    }

    /// The canonical text a Solana wallet shows and signs (D-212).
    pub fn solana_text(&self, context: &ProtocolContext) -> String {
        let chain = hex(context.chain_id().as_bytes());
        match &self.op {
            WalletOp::Approve { agent, name } => format!(
                "Sagittarius: approve an agent key for this account\nChain: {chain}\nAccount nonce: {}\nAgent: {}\nAgent name: {}\n{NOTICE}",
                self.nonce,
                hex(agent.as_bytes()),
                String::from_utf8_lossy(name),
            ),
            WalletOp::Revoke { agent } => format!(
                "Sagittarius: revoke an agent key of this account\nChain: {chain}\nAccount nonce: {}\nAgent: {}",
                self.nonce,
                hex(agent.as_bytes()),
            ),
            WalletOp::Bond { validator, amount } => format!(
                "Sagittarius: bond stake to a validator\nChain: {chain}\nAccount nonce: {}\nValidator: {}\nAmount: {amount}\n{BOND_NOTICE}",
                self.nonce,
                hex(validator.as_bytes()),
            ),
            WalletOp::Unbond { validator, amount } => format!(
                "Sagittarius: unbond stake from a validator\nChain: {chain}\nAccount nonce: {}\nValidator: {}\nAmount: {amount}",
                self.nonce,
                hex(validator.as_bytes()),
            ),
        }
    }

    /// The bytes a Solana wallet signed in `format`.
    pub fn solana_message(&self, context: &ProtocolContext, format: SolanaFormat) -> Vec<u8> {
        let text = self.solana_text(context).into_bytes();
        match (format, &self.wallet) {
            (SolanaFormat::OffchainV1, Wallet::Solana(key)) => {
                let mut out = OCMS_DOMAIN.to_vec();
                out.extend([0x01, 0x01]);
                out.extend(key.as_bytes());
                out.extend(text);
                out
            }
            _ => text,
        }
    }

    /// Whether the wallet signed this action for `context`.
    pub fn verify(
        &self,
        context: &ProtocolContext,
        wallet: &impl WalletVerifier,
    ) -> Result<(), SignatureError> {
        match (&self.wallet, &self.proof) {
            (Wallet::Ethereum(address), Proof::Ethereum(sig)) => {
                let signer = wallet.recover_ethereum(&self.eip712_digest(context, wallet), sig)?;
                if &signer == address {
                    Ok(())
                } else {
                    Err(SignatureError::BadSignature)
                }
            }
            (Wallet::Solana(key), Proof::Solana { format, signature }) => {
                wallet.verify_message(key, &self.solana_message(context, *format), signature)
            }
            _ => Err(SignatureError::BadSignature),
        }
    }
}

/// Payload entry kind `0x03`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentTransaction {
    /// The wallet account it acts for.
    pub account: AccountId,
    pub agent: PublicKeyBytes,
    /// The wallet nonce of the approval it acts under.
    pub approval: u64,
    /// The agent's own next nonce.
    pub nonce: u64,
    pub body: Vec<u8>,
    pub signature: SignatureBytes,
}

impl Encode for AgentTransaction {
    fn encode(&self, out: &mut Vec<u8>) {
        self.account.encode(out);
        self.agent.encode(out);
        self.approval.encode(out);
        self.nonce.encode(out);
        encode_bytes(&self.body, out);
        self.signature.encode(out);
    }
}

impl Decode for AgentTransaction {
    fn decode(reader: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            account: AccountId::decode(reader)?,
            agent: PublicKeyBytes::decode(reader)?,
            approval: u64::decode(reader)?,
            nonce: u64::decode(reader)?,
            body: reader.bytes()?.to_vec(),
            signature: SignatureBytes::decode(reader)?,
        })
    }
}

impl AgentTransaction {
    /// Decodes payload entry bytes after the kind, at most `max` bytes.
    pub fn from_entry(bytes: &[u8], max: u32) -> Result<Self, DecodeError> {
        if bytes.len() > max as usize {
            return Err(DecodeError::Invalid(
                "agent transaction exceeds max_tx_bytes",
            ));
        }
        decode_exact(bytes, DecodeLimits::new(max, 0))
    }

    /// `context ‖ account ‖ agent ‖ approval ‖ nonce ‖ body`.
    pub fn preimage(&self, context: &ProtocolContext) -> Vec<u8> {
        let mut out = Vec::with_capacity(34 + 32 + 32 + 16 + 4 + self.body.len());
        context.encode(&mut out);
        self.account.encode(&mut out);
        self.agent.encode(&mut out);
        self.approval.encode(&mut out);
        self.nonce.encode(&mut out);
        encode_bytes(&self.body, &mut out);
        out
    }

    pub fn id(&self, hasher: &impl Hasher, context: &ProtocolContext) -> Digest {
        hasher.digest(Domain::AgentTransaction, &self.preimage(context))
    }

    /// The agent's signature check, for a batch (D-137); `preimage` is
    /// [`AgentTransaction::preimage`].
    pub fn check<'a>(&'a self, preimage: &'a [u8]) -> SignatureCheck<'a> {
        SignatureCheck {
            key: &self.agent,
            domain: Domain::AgentSignature,
            statement: preimage,
            signature: &self.signature,
        }
    }

    /// Signs `body` for `account` as `agent` (clients and tests).
    pub fn sign(
        agent: &impl sagittarius_types::Signer,
        context: &ProtocolContext,
        account: AccountId,
        approval: u64,
        nonce: u64,
        body: Vec<u8>,
    ) -> Self {
        let mut tx = Self {
            account,
            agent: agent.public_key(),
            approval,
            nonce,
            body,
            signature: SignatureBytes::new([0; 64]),
        };
        tx.signature = agent.sign(Domain::AgentSignature, &tx.preimage(context));
        tx
    }
}

/// An agent's record in state (element `0x05`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRecord {
    /// The wallet nonce of its approval.
    pub approval: u64,
    /// Block time from which it no longer acts.
    pub expires_at: u64,
    /// Its next nonce.
    pub nonce: u64,
    pub name: Vec<u8>,
}

/// Why an agent transaction was refused (receipt `0x06`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentRefusal {
    UnknownAgent,
    OtherApproval,
    Expired,
    NotPermitted,
}

impl AgentRefusal {
    /// Its name in reads.
    pub fn name(self) -> &'static str {
        match self {
            Self::UnknownAgent => "unknown_agent",
            Self::OtherApproval => "other_approval",
            Self::Expired => "expired",
            Self::NotPermitted => "not_permitted",
        }
    }

    pub fn code(self) -> u8 {
        match self {
            Self::UnknownAgent => 0,
            Self::OtherApproval => 1,
            Self::Expired => 2,
            Self::NotPermitted => 3,
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::UnknownAgent,
            1 => Self::OtherApproval,
            2 => Self::Expired,
            3 => Self::NotPermitted,
            _ => return None,
        })
    }
}

/// What a wallet action did (receipt `0x07`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalletOutcome {
    Approved,
    Revoked,
    TooManyAgents,
    UnknownAgent,
    /// Version 5 (D-220).
    Bonded,
    Unbonded,
    NotOperator,
    InsufficientBalance,
    InsufficientBond,
    KeyRemoved,
    ZeroAmount,
}

const WALLET_OUTCOMES: [WalletOutcome; 11] = [
    WalletOutcome::Approved,
    WalletOutcome::Revoked,
    WalletOutcome::TooManyAgents,
    WalletOutcome::UnknownAgent,
    WalletOutcome::Bonded,
    WalletOutcome::Unbonded,
    WalletOutcome::NotOperator,
    WalletOutcome::InsufficientBalance,
    WalletOutcome::InsufficientBond,
    WalletOutcome::KeyRemoved,
    WalletOutcome::ZeroAmount,
];

impl WalletOutcome {
    /// Its name in reads.
    pub fn name(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::Revoked => "revoked",
            Self::TooManyAgents => "too_many_agents",
            Self::UnknownAgent => "unknown_agent",
            Self::Bonded => "bonded",
            Self::Unbonded => "unbonded",
            Self::NotOperator => "not_operator",
            Self::InsufficientBalance => "insufficient_balance",
            Self::InsufficientBond => "insufficient_bond",
            Self::KeyRemoved => "key_removed",
            Self::ZeroAmount => "zero_amount",
        }
    }

    pub fn code(self) -> u8 {
        match self {
            Self::Approved => 0,
            Self::Revoked => 1,
            Self::TooManyAgents => 2,
            Self::UnknownAgent => 3,
            Self::Bonded => 4,
            Self::Unbonded => 5,
            Self::NotOperator => 6,
            Self::InsufficientBalance => 7,
            Self::InsufficientBond => 8,
            Self::KeyRemoved => 9,
            Self::ZeroAmount => 10,
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        WALLET_OUTCOMES.get(usize::from(code)).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_one_to_32_safe_bytes() {
        for good in [
            &b"Laptop"[..],
            b"Phone 2",
            b"a",
            b"work_pc-1.home",
            &[b'x'; 32],
        ] {
            assert!(valid_name(good), "{good:?}");
        }
        for bad in [
            &b""[..],
            &[b'x'; 33],
            b"Laptop\nYes",
            b"tab\t",
            b"caf\xc3\xa9",
            b"a:b",
            b"<x>",
        ] {
            assert!(!valid_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn refusal_and_outcome_codes_round_trip() {
        for code in 0..4 {
            assert_eq!(
                AgentRefusal::from_code(code).map(AgentRefusal::code),
                Some(code)
            );
            assert_eq!(
                WalletOutcome::from_code(code).map(WalletOutcome::code),
                Some(code)
            );
        }
        assert_eq!(AgentRefusal::from_code(4), None);
        // Version 5 adds outcomes 4 to 10 (D-220).
        for code in 4..=10 {
            assert_eq!(
                WalletOutcome::from_code(code).map(WalletOutcome::code),
                Some(code)
            );
        }
        assert_eq!(WalletOutcome::from_code(11), None);
    }
}
