----------------------------- MODULE HotStuff2 -----------------------------
(***************************************************************************)
(* Safety model of pipelined HotStuff-2 as specified in docs/protocol.md.  *)
(*                                                                         *)
(* Modeled: the five safety-critical rules -- one vote per view, the vote  *)
(* rule, the lock update, block validity, and the commit check -- under    *)
(* stake-weighted quorums.                                                 *)
(*                                                                         *)
(* Over-approximations (each only adds behaviors, so safety here implies   *)
(* safety of the full protocol):                                           *)
(*   - Byzantine validators sign every block in every view.               *)
(*   - Any validator may propose, and may propose several blocks per view, *)
(*     so honest leaders are treated as possibly equivocating.             *)
(*   - Honest validators may vote in any view above their last vote: view  *)
(*     entry evidence, timeouts (which only raise last_voted_view), the    *)
(*     leader wait, NewView, and halting are omitted.                      *)
(*   - Every QC is visible to every node, so commits are evaluated on the  *)
(*     global set of certificates.                                         *)
(*                                                                         *)
(* A QC for block b is formed in view ViewOf(b) once honest votes for b    *)
(* plus all Byzantine power reach the quorum threshold.                   *)
(*                                                                         *)
(* State-space reductions. Each keeps every reachable configuration of    *)
(* proposed and certified blocks, which is all the properties read:       *)
(*   R1 Votes are kept as the honest power tallied per block, not as voter *)
(*      sets. An honest vote for b sets last_voted_view to ViewOf(b), so   *)
(*      the vote rule alone stops anyone voting for b twice; who voted     *)
(*      changes nothing else.                                              *)
(*   R2 Tallies stop at certification. A further vote changes no           *)
(*      certificate and only raises the voter's last vote and lock, which  *)
(*      can only disable its later votes.                                  *)
(*   R3 A proposal is created together with its first honest vote.         *)
(*      Byzantine power is below quorum, so a block no honest validator    *)
(*      votes for is never certified and can never be committed or justify *)
(*      a proposal; delaying a proposal to its first vote is always        *)
(*      possible because certification is monotone.                        *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS
    Honest,         \* honest validators
    Byzantine,      \* Byzantine validators
    Power,          \* voting power of each validator
    MaxView,        \* views are 1..MaxView; genesis is view 0
    BlocksPerView,  \* maximum distinct proposals per view
    LockRule        \* TRUE for the protocol; FALSE only to validate the model

Validators == Honest \cup Byzantine

ASSUME Honest \cap Byzantine = {}
ASSUME Power \in [Validators -> Nat \ {0}]
ASSUME MaxView \in Nat \ {0} /\ BlocksPerView \in Nat \ {0}
ASSUME LockRule \in BOOLEAN

RECURSIVE SumPower(_)
SumPower(S) ==
    IF S = {} THEN 0
    ELSE LET v == CHOOSE x \in S : TRUE IN Power[v] + SumPower(S \ {v})

TotalPower == SumPower(Validators)
ByzantinePower == SumPower(Byzantine)
Quorum == TotalPower - (TotalPower - 1) \div 3
FaultAssumption == 3 * ByzantinePower < TotalPower

(* Honest power that certifies a block together with all Byzantine power. *)
(* Positive whenever Byzantine power is below quorum, which R3 requires   *)
(* and which also holds in the configurations that break the fault bound. *)
Needed == Quorum - ByzantinePower
ASSUME ByzantinePower < Quorum

(* Block <<v, k>> is the k-th proposal of view v. *)
Genesis == <<0, 1>>
NoBlock == <<0, 0>>
Ids == {Genesis} \cup ((1..MaxView) \X (1..BlocksPerView))
ViewOf(b) == b[1]

VARIABLES
    parent,         \* parent[b] = parent of b, or NoBlock if b is not proposed
    tally,          \* honest power voted for b, capped at Needed (R1, R2)
    lastVoted,      \* last_voted_view per honest validator
    lockedView      \* view of locked_qc per honest validator

vars == <<parent, tally, lastVoted, lockedView>>

Exists(b) == b = Genesis \/ parent[b] # NoBlock
Blocks == {b \in Ids : Exists(b)}
Certified(b) == b = Genesis \/ (Exists(b) /\ tally[b] = Needed)
CertifiedBlocks == {b \in Blocks : Certified(b)}

TypeOK ==
    /\ parent \in [Ids -> Ids \cup {NoBlock}]
    /\ tally \in [Ids -> 0..Needed]
    /\ lastVoted \in [Honest -> 0..MaxView]
    /\ lockedView \in [Honest -> 0..MaxView]

Init ==
    /\ parent = [b \in Ids |-> NoBlock]
    /\ tally = [b \in Ids |-> 0]
    /\ lastVoted = [h \in Honest |-> 0]
    /\ lockedView = [h \in Honest |-> 0]

(* Transition V2: vote in view v for a block whose justify certifies a     *)
(* block of view jv, if v is above last_voted_view and the justify ranks  *)
(* at least as high as the lock; then lock := justify.                    *)
CanVote(h, v, jv) ==
    /\ v > lastVoted[h]
    /\ LockRule => jv >= lockedView[h]

CastVote(h, b, v, jv) ==
    /\ tally' = [tally EXCEPT ![b] =
                    IF @ + Power[h] >= Needed THEN Needed ELSE @ + Power[h]]
    /\ lastVoted' = [lastVoted EXCEPT ![h] = v]
    /\ lockedView' = [lockedView EXCEPT ![h] = jv]

(* A leader proposes <<v, k>> with justify = QC of p, and honest h casts  *)
(* the first vote for it (R3). Block validity: the justify certifies the  *)
(* parent and v > justify.view. Tags are filled in order to avoid         *)
(* duplicate states.                                                      *)
ProposeAndVote(h, v, k, p) ==
    /\ ~Exists(<<v, k>>)
    /\ \A j \in 1..(k - 1) : Exists(<<v, j>>)
    /\ ViewOf(p) < v
    /\ CanVote(h, v, ViewOf(p))
    /\ parent' = [parent EXCEPT ![<<v, k>>] = p]
    /\ CastVote(h, <<v, k>>, v, ViewOf(p))

(* A further honest vote for a proposed, not yet certified block (R2). *)
HonestVote(h, b) ==
    /\ CanVote(h, ViewOf(b), ViewOf(parent[b]))
    /\ CastVote(h, b, ViewOf(b), ViewOf(parent[b]))
    /\ UNCHANGED parent

Next ==
    LET cert == CertifiedBlocks IN
    \/ \E h \in Honest, v \in 1..MaxView, k \in 1..BlocksPerView, p \in cert :
           ProposeAndVote(h, v, k, p)
    \/ \E h \in Honest, b \in Blocks \ cert : HonestVote(h, b)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
(* Chain relations, defined for proposed blocks. Views strictly increase  *)
(* from parent to child, so the walk stops once it is at or below a.      *)

RECURSIVE AncestorOrSelf(_, _)
AncestorOrSelf(a, d) ==
    IF a = d THEN TRUE
    ELSE IF ViewOf(d) <= ViewOf(a) THEN FALSE
    ELSE AncestorOrSelf(a, parent[d])

Conflicting(a, b) == ~AncestorOrSelf(a, b) /\ ~AncestorOrSelf(b, a)

(* Transition C1: b is directly committed when a child of b, certified in *)
(* the next view, exists.                                                 *)
DirectlyCommittedIn(cert) ==
    {parent[c] : c \in {x \in cert \ {Genesis} :
                            ViewOf(x) = ViewOf(parent[x]) + 1}}

CommittedBlocks ==
    LET direct == DirectlyCommittedIn(CertifiedBlocks)
    IN {b \in Blocks : \E d \in direct : AncestorOrSelf(b, d)}

-----------------------------------------------------------------------------
(* Properties expected to hold. *)

(* Safety theorem: committed blocks form a single chain. *)
Safety ==
    LET committed == CommittedBlocks
    IN \A a, b \in committed : ~Conflicting(a, b)

(* Lemma 1: at most one certified block per view. *)
OneCertificatePerView ==
    LET cert == CertifiedBlocks \ {Genesis}
    IN \A a, b \in cert : ViewOf(a) = ViewOf(b) => a = b

(* Lemma 2: every certificate at or above a direct commit extends it. *)
CommitLock ==
    LET cert == CertifiedBlocks
    IN \A b \in DirectlyCommittedIn(cert), c \in cert :
           ViewOf(c) >= ViewOf(b) => AncestorOrSelf(b, c)

(* Locks never move backwards for honest validators. *)
LockMonotonic ==
    [][\A h \in Honest : lockedView'[h] >= lockedView[h]]_vars

-----------------------------------------------------------------------------
(* Witnesses, expected to be VIOLATED: they show the model reaches        *)
(* non-trivial commits and certified forks, so the checks are not vacuous. *)

NoCommitAboveView2 ==
    \A b \in DirectlyCommittedIn(CertifiedBlocks) : ViewOf(b) < 2

NoCertifiedFork ==
    LET cert == CertifiedBlocks
    IN \A a, b \in cert : ~Conflicting(a, b)

=============================================================================
