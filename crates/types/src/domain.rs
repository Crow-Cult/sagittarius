//! Hash domains.

/// Hash domains. Each context string is part of protocol version 0 and must
/// never change; a new meaning needs a new domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Domain {
    ValidatorId,
    ValidatorSet,
    ProtocolConfig,
    BlockId,
    Payload,
    Transaction,
    ProposalSignature,
    VoteSignature,
    TimeoutSignature,
    LeaderElection,
    AccountId,
    TransactionSignature,
    /// The toy executor's local state root (D-52); not certified (D-19).
    StateRoot,
    /// A validator's binding of its transport key (D-75).
    NetworkIdentity,
    /// One element of the state root's multiset hash (D-99).
    StateElement,
    /// A validator's vote for the state root at a certified height (D-127).
    StateSignature,
    /// A validator's signature on a set change for the next epoch (D-149).
    SetChangeSignature,
    /// An element's path in the commitment version 2 tree (D-202).
    StateKey,
    /// A leaf of the commitment version 2 tree (D-202).
    StateLeaf,
    /// An inner node of the commitment version 2 tree (D-202).
    StateNode,
    /// A wallet account's ID, from its scheme and address (D-209).
    WalletAccountId,
    /// A wallet action's ID (D-212).
    WalletAction,
    /// An agent transaction's ID (D-212).
    AgentTransaction,
    /// What an agent key signs (D-212).
    AgentSignature,
    /// What a validator key signs to name its operator account (D-217).
    OperatorRegistration,
    /// A registration's ID (D-220).
    Registration,
    /// Evidence's ID (D-218, D-220).
    Evidence,
}

impl Domain {
    pub const ALL: [Self; 27] = [
        Self::ValidatorId,
        Self::ValidatorSet,
        Self::ProtocolConfig,
        Self::BlockId,
        Self::Payload,
        Self::Transaction,
        Self::ProposalSignature,
        Self::VoteSignature,
        Self::TimeoutSignature,
        Self::LeaderElection,
        Self::AccountId,
        Self::TransactionSignature,
        Self::StateRoot,
        Self::NetworkIdentity,
        Self::StateElement,
        Self::StateSignature,
        Self::SetChangeSignature,
        Self::StateKey,
        Self::StateLeaf,
        Self::StateNode,
        Self::WalletAccountId,
        Self::WalletAction,
        Self::AgentTransaction,
        Self::AgentSignature,
        Self::OperatorRegistration,
        Self::Registration,
        Self::Evidence,
    ];

    pub const fn context(self) -> &'static str {
        match self {
            Self::ValidatorId => "sagittarius 2026-10-30 v0 validator-id",
            Self::ValidatorSet => "sagittarius 2026-10-30 v0 validator-set",
            Self::ProtocolConfig => "sagittarius 2026-10-30 v0 protocol-config",
            Self::BlockId => "sagittarius 2026-10-30 v0 block-id",
            Self::Payload => "sagittarius 2026-10-30 v0 payload",
            Self::Transaction => "sagittarius 2026-10-30 v0 transaction",
            Self::ProposalSignature => "sagittarius 2026-10-30 v0 proposal-signature",
            Self::VoteSignature => "sagittarius 2026-10-30 v0 vote-signature",
            Self::TimeoutSignature => "sagittarius 2026-10-30 v0 timeout-signature",
            Self::LeaderElection => "sagittarius 2026-10-30 v0 leader-election",
            Self::AccountId => "sagittarius 2026-10-31 v0 account-id",
            Self::TransactionSignature => "sagittarius 2026-10-31 v0 transaction-signature",
            Self::StateRoot => "sagittarius 2026-11-04 v0 state-root",
            Self::NetworkIdentity => "sagittarius 2026-11-04 v0 network-identity",
            Self::StateElement => "sagittarius 2026-11-04 v0 state-element",
            Self::StateSignature => "sagittarius 2026-11-07 v0 state-signature",
            Self::SetChangeSignature => "sagittarius 2026-11-13 v0 set-change-signature",
            Self::StateKey => "sagittarius 2026-11-24 v0 state-key",
            Self::StateLeaf => "sagittarius 2026-11-24 v0 state-leaf",
            Self::StateNode => "sagittarius 2026-11-24 v0 state-node",
            Self::WalletAccountId => "sagittarius 2026-11-26 v0 wallet-account-id",
            Self::WalletAction => "sagittarius 2026-11-26 v0 wallet-action",
            Self::AgentTransaction => "sagittarius 2026-11-26 v0 agent-transaction",
            Self::AgentSignature => "sagittarius 2026-11-26 v0 agent-signature",
            Self::OperatorRegistration => "sagittarius 2026-11-27 v0 operator-registration",
            Self::Registration => "sagittarius 2026-11-27 v0 registration",
            Self::Evidence => "sagittarius 2026-11-27 v0 evidence",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn context_strings_are_distinct() {
        let contexts: BTreeSet<_> = Domain::ALL.iter().map(|d| d.context()).collect();
        assert_eq!(contexts.len(), Domain::ALL.len());
    }
}
