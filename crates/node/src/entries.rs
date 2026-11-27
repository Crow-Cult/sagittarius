//! Wallet actions and agent transactions in the node (W4.5, D-212, D-214):
//! the exchange's rules for the mempool, and how a committed block moves
//! each lane.

use sagittarius_crypto::{Blake3Hasher, CachedVerifier, WalletChecks};
use sagittarius_orderbook::wallet::{AgentTransaction, Wallet, WalletAction};
use sagittarius_orderbook::{Action, Body};
use sagittarius_types::{
    AccountId, Domain, ENTRY_AGENT_TRANSACTION, ENTRY_WALLET_ACTION, EntryRules, Identified, Lane,
    ProtocolContext, ProtocolLimits, TxId, Verifier,
};

type Exec = sagittarius_config::AppExecutor<Blake3Hasher, CachedVerifier>;

/// A decoded wallet entry.
pub enum WalletEntry {
    Action(WalletAction),
    Agent(AgentTransaction),
}

impl WalletEntry {
    /// `kind ‖ body` of a version 4 exchange chain, if it decodes.
    pub fn decode(
        entry: &[u8],
        context: &ProtocolContext,
        limits: &ProtocolLimits,
    ) -> Option<Self> {
        if !context.is_v4() {
            return None;
        }
        let (&kind, body) = entry.split_first()?;
        match kind {
            // D-220: Bond and Unbond do not decode before version 5.
            ENTRY_WALLET_ACTION => WalletAction::from_entry(body, limits.max_tx_bytes)
                .ok()
                .filter(|a| context.is_v5() || !a.op.is_stake())
                .map(Self::Action),
            ENTRY_AGENT_TRANSACTION => AgentTransaction::from_entry(body, limits.max_tx_bytes)
                .ok()
                .map(Self::Agent),
            _ => None,
        }
    }

    pub fn id(&self, context: &ProtocolContext) -> TxId {
        TxId::new(match self {
            Self::Action(a) => a.id(&Blake3Hasher, context),
            Self::Agent(t) => t.id(&Blake3Hasher, context),
        })
    }

    pub fn lane(&self) -> Lane {
        match self {
            Self::Action(a) => Lane::Account(a.account(&Blake3Hasher)),
            Self::Agent(t) => Lane::Agent(t.account, t.agent),
        }
    }

    pub fn nonce(&self) -> u64 {
        match self {
            Self::Action(a) => a.nonce,
            Self::Agent(t) => t.nonce,
        }
    }

    /// The account whose state it changes.
    pub fn account(&self) -> AccountId {
        match self.lane() {
            Lane::Account(a) | Lane::Agent(a, _) => a,
        }
    }
}

/// The exchange's rules over the committed state (D-214), for one
/// admission.
pub struct ExchangeRules<'a> {
    pub executor: &'a Exec,
    pub context: ProtocolContext,
    pub limits: ProtocolLimits,
    pub verifier: &'a CachedVerifier,
    /// The latest committed block's time: an agent expired by then is
    /// refused (D-212).
    pub now: u64,
}

impl EntryRules for ExchangeRules<'_> {
    fn identify(&self, entry: &[u8]) -> Option<Identified> {
        let decoded = WalletEntry::decode(entry, &self.context, &self.limits)?;
        // Agents place and cancel only; a body that execution would refuse
        // never takes room or block space (D-212).
        if let WalletEntry::Agent(tx) = &decoded {
            let body = Body::decode(&tx.body).ok()?;
            if body
                .actions
                .iter()
                .any(|a| !matches!(a, Action::Place { .. } | Action::Cancel { .. }))
            {
                return None;
            }
        }
        Some(Identified {
            id: decoded.id(&self.context),
            lane: decoded.lane(),
            nonce: decoded.nonce(),
        })
    }

    fn next_nonce(&self, entry: &[u8], found: &Identified) -> Result<u64, &'static str> {
        match found.lane {
            Lane::Account(account) => Ok(self.executor.nonce(&account)),
            Lane::Agent(account, agent) => {
                let Some(WalletEntry::Agent(tx)) =
                    WalletEntry::decode(entry, &self.context, &self.limits)
                else {
                    return Err("not an agent transaction");
                };
                let record = self
                    .executor
                    .exchange()
                    .and_then(|e| e.agent(&account, &agent))
                    .ok_or("unknown agent: its approval is not committed, or it was revoked")?;
                if record.approval != tx.approval {
                    return Err("the agent was approved again: sign under the new approval");
                }
                if record.expires_at <= self.now {
                    return Err("the agent's approval expired");
                }
                Ok(record.nonce)
            }
        }
    }

    fn verify(&self, entry: &[u8]) -> bool {
        match WalletEntry::decode(entry, &self.context, &self.limits) {
            Some(WalletEntry::Action(action)) => {
                let keys_ok = action
                    .op
                    .agent()
                    .is_none_or(|a| self.verifier.check_key(a).is_ok())
                    && match &action.wallet {
                        Wallet::Solana(key) => self.verifier.check_key(key).is_ok(),
                        Wallet::Ethereum(_) => true,
                    };
                keys_ok && action.verify(&self.context, &WalletChecks).is_ok()
            }
            Some(WalletEntry::Agent(tx)) => self
                .verifier
                .verify(
                    &tx.agent,
                    Domain::AgentSignature,
                    &tx.preimage(&self.context),
                    &tx.signature,
                )
                .is_ok(),
            None => false,
        }
    }
}

/// Each lane's committed next nonce after execution, for the mempool: an
/// agent that is gone or expired takes nothing more (`u64::MAX`).
pub fn lane_nonce(executor: &Exec, lane: Lane, now: u64) -> u64 {
    match lane {
        Lane::Account(account) => executor.nonce(&account),
        Lane::Agent(account, agent) => executor
            .exchange()
            .and_then(|e| e.agent(&account, &agent))
            .filter(|r| r.expires_at > now)
            .map_or(u64::MAX, |r| r.nonce),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sagittarius_config::Application;
    use sagittarius_crypto::Ed25519Signer;
    use sagittarius_orderbook::wallet::{Proof, SolanaFormat, WalletOp};
    use sagittarius_orderbook::{AGENT_LIFETIME_MS, ExchangeGenesis};
    use sagittarius_testkit::TestNetwork;
    use sagittarius_types::{
        Encode, Executor, Millis, ParentCertificate, Payload, PublicKeyBytes, Round,
        SignatureBytes, Timing,
    };

    const T0: u64 = 1_764_000_000_000;

    /// A version 4 exchange with a Solana wallet whose agent was approved
    /// by a block at `T0`.
    fn approved() -> (TestNetwork, Exec, AgentTransaction) {
        use ed25519_dalek::Signer as _;
        let key = ed25519_dalek::SigningKey::from_bytes(&[0x21; 32]);
        let wallet = Wallet::Solana(PublicKeyBytes::new(key.verifying_key().to_bytes()));
        let account = wallet.account(&Blake3Hasher);
        let net = TestNetwork::with_version(
            &[1, 1, 1, 1],
            Timing::DEFAULT,
            ProtocolLimits::DEFAULT,
            Application::Exchange(ExchangeGenesis::devnet([account], 1 << 30, None)),
            Some(4),
        );
        let ctx = *net.context();
        let agent = Ed25519Signer::from_seed([0x41; 32]);
        let mut action = WalletAction {
            wallet,
            nonce: 0,
            op: WalletOp::Approve {
                agent: agent.public_key(),
                name: b"Laptop".to_vec(),
            },
            proof: Proof::Solana {
                format: SolanaFormat::RawText,
                signature: SignatureBytes::new([0; 64]),
            },
        };
        let signature = key.sign(&action.solana_message(&ctx, SolanaFormat::RawText));
        action.proof = Proof::Solana {
            format: SolanaFormat::RawText,
            signature: SignatureBytes::new(signature.to_bytes()),
        };
        let mut entry = vec![ENTRY_WALLET_ACTION];
        action.encode(&mut entry);
        let mut exec = Exec::new(net.genesis(), Blake3Hasher, CachedVerifier::default());
        let parent = net.genesis_parent();
        let block = net.block_at(
            &parent,
            ParentCertificate::Genesis,
            Round::new(1),
            Payload::new(vec![entry]),
            Millis::new(T0),
        );
        let block = net
            .block_validator()
            .validate_block(block, &parent)
            .unwrap();
        exec.apply_committed(&block).unwrap();
        let body = Body::new(vec![]).to_canonical_bytes();
        let tx = AgentTransaction::sign(&agent, &ctx, account, 0, 0, body);
        (net, exec, tx)
    }

    fn rules<'a>(
        net: &TestNetwork,
        exec: &'a Exec,
        verifier: &'a CachedVerifier,
        now: u64,
    ) -> ExchangeRules<'a> {
        ExchangeRules {
            executor: exec,
            context: *net.context(),
            limits: *net.genesis().limits(),
            verifier,
            now,
        }
    }

    #[test]
    fn an_agent_is_refused_from_its_expiry_by_the_latest_block_time() {
        let (net, exec, tx) = approved();
        let verifier = CachedVerifier::default();
        let mut entry = vec![ENTRY_AGENT_TRANSACTION];
        tx.encode(&mut entry);
        let last = T0 + AGENT_LIFETIME_MS - 1;
        let live = rules(&net, &exec, &verifier, last);
        let found = live.identify(&entry).unwrap();
        assert_eq!(found.lane, Lane::Agent(tx.account, tx.agent));
        assert_eq!(live.next_nonce(&entry, &found), Ok(0));
        assert!(live.verify(&entry));
        assert_eq!(lane_nonce(&exec, found.lane, last), 0);
        let expired = rules(&net, &exec, &verifier, T0 + AGENT_LIFETIME_MS);
        assert_eq!(
            expired.next_nonce(&entry, &found),
            Err("the agent's approval expired")
        );
        assert_eq!(
            lane_nonce(&exec, found.lane, T0 + AGENT_LIFETIME_MS),
            u64::MAX
        );
        // Another approval, and an unknown agent, are refused too.
        let mut other = tx.clone();
        other.approval = 1;
        let mut entry = vec![ENTRY_AGENT_TRANSACTION];
        other.encode(&mut entry);
        assert!(
            live.next_nonce(&entry, &found)
                .unwrap_err()
                .contains("approved again")
        );
        assert!(!live.verify(&entry), "the approval is signed");
        let unknown = Lane::Agent(tx.account, PublicKeyBytes::new([7; 32]));
        assert_eq!(lane_nonce(&exec, unknown, last), u64::MAX);
    }
}
