//! D-127: state votes become certificates; own roots are checked.

use sagittarius_consensus::{Certified, StateCertifier};
use sagittarius_crypto::Ed25519Verifier;
use sagittarius_testkit::TestNetwork;
use sagittarius_types::{
    BlockId, COMMITMENT_LTHASH, Digest, EpochNumber, Height, StateClaim, StateVote,
};

fn claim(height: u64, root: u8) -> StateClaim {
    StateClaim {
        height: Height::new(height),
        block_id: BlockId::new(Digest::new([u8::try_from(height % 256).unwrap(); 32])),
        commitment: COMMITMENT_LTHASH,
        state_root: Digest::new([root; 32]),
        next_set_hash: None,
    }
}

#[test]
fn a_quorum_forms_once_and_a_different_own_root_is_divergence() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let certs = net.genesis().cert_verifier(&Ed25519Verifier);
    let vote = |i: usize, c: StateClaim| {
        certs
            .verify_state_vote(&StateVote::sign(
                net.signer(i),
                *net.context(),
                EpochNumber::ZERO,
                c,
                net.id(i),
            ))
            .unwrap()
    };
    let mut c = StateCertifier::new();
    let applied = Height::new(10);
    assert_eq!(c.own(claim(10, 1)), Certified::Nothing);
    assert_eq!(
        c.add(&certs, vote(0, claim(10, 1)), applied),
        Certified::Nothing
    );
    // A second, different vote from the same validator does not count.
    assert_eq!(
        c.add(&certs, vote(0, claim(10, 2)), applied),
        Certified::Nothing
    );
    assert_eq!(c.conflicting, 1);
    assert_eq!(
        c.add(&certs, vote(1, claim(10, 2)), applied),
        Certified::Nothing
    );
    assert_eq!(
        c.add(&certs, vote(2, claim(10, 1)), applied),
        Certified::Nothing
    );
    let formed = c.add(&certs, vote(3, claim(10, 1)), applied);
    let Certified::Formed(cert) = formed else {
        panic!("{formed:?}");
    };
    assert_eq!(*cert.claim(), claim(10, 1));
    assert_eq!(cert.power(), 3);
    assert_eq!(c.latest(), Some(Height::new(10)));
    // Late votes after the certificate change nothing.
    assert_eq!(
        c.add(&certs, vote(1, claim(10, 1)), applied),
        Certified::Nothing
    );

    // Others certify height 20 before this node executes it; its own root
    // then disagrees.
    for i in 1..4 {
        let _ = c.add(&certs, vote(i, claim(20, 5)), applied);
    }
    assert!(c.certified(Height::new(20)).is_some());
    assert_eq!(
        c.own(claim(20, 6)),
        Certified::Diverged {
            ours: claim(20, 6),
            certified: claim(20, 5)
        }
    );
    // Or the certificate forms after the own claim.
    assert_eq!(c.own(claim(30, 7)), Certified::Nothing);
    let mut last = Certified::Nothing;
    for i in 1..4 {
        last = c.add(&certs, vote(i, claim(30, 8)), applied);
    }
    assert!(matches!(last, Certified::Diverged { .. }), "{last:?}");
    // Votes far ahead of this node are not kept.
    assert_eq!(
        c.add(&certs, vote(0, claim(2_000, 1)), applied),
        Certified::Nothing
    );
    assert_eq!(c.open(), 0);
}

/// D-177: a follower takes certificates from committed ranges; each is
/// compared with its own root at that height and counted once.
#[test]
fn a_received_certificate_is_checked_against_the_own_root_once() {
    let net = TestNetwork::new(&[1, 1, 1, 1]);
    let certs = net.genesis().cert_verifier(&Ed25519Verifier);
    let cert_of = |c: StateClaim| {
        let votes: Vec<_> = (0..3)
            .map(|i| {
                certs
                    .verify_state_vote(&StateVote::sign(
                        net.signer(i),
                        *net.context(),
                        EpochNumber::ZERO,
                        c,
                        net.id(i),
                    ))
                    .unwrap()
            })
            .collect();
        certs.assemble_state_cert(&votes).unwrap()
    };
    let mut c = StateCertifier::new();
    assert_eq!(c.own(claim(10, 1)), Certified::Nothing);
    let cert = cert_of(claim(10, 1));
    assert_eq!(c.received(cert.clone()), Certified::Formed(cert.clone()));
    assert_eq!(c.received(cert), Certified::Nothing, "counted once");
    assert_eq!(c.latest(), Some(Height::new(10)));
    // A certificate for a root this node did not reach is divergence.
    assert_eq!(c.own(claim(20, 2)), Certified::Nothing);
    assert_eq!(
        c.received(cert_of(claim(20, 3))),
        Certified::Diverged {
            ours: claim(20, 2),
            certified: claim(20, 3)
        }
    );
    // Above its own claims it is taken as it is.
    let ahead = cert_of(claim(30, 4));
    assert_eq!(c.received(ahead.clone()), Certified::Formed(ahead));
}
