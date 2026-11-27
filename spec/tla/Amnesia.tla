------------------------------ MODULE Amnesia -------------------------------
(***************************************************************************)
(* E9.5 (D-223): accountability beyond the fault bound.                    *)
(*                                                                         *)
(* HotStuff2.tla lets Byzantine validators sign everything, which is right *)
(* for safety under the bound but says nothing about who can be blamed     *)
(* when the bound is broken. Here Byzantine votes are explicit, and each   *)
(* Byzantine validator votes at most once per view: it never signs two    *)
(* statements for one slot, so D-218's evidence never applies. It may     *)
(* ignore its lock and vote in views in any order ("amnesia").            *)
(*                                                                         *)
(* Questions asked of TLC:                                                 *)
(*   1. Can committed blocks conflict with no same-slot conflict? (Safety  *)
(*      under amnesia_fork.cfg: expected VIOLATED.)                        *)
(*   2. When they do, is a third of the power provably culpable from       *)
(*      signed votes and block headers alone, by a lock violation: two    *)
(*      votes by one key, in views v1 < v2, where the block voted in v2   *)
(*      justifies a lower view than the block voted in v1? An honest      *)
(*      validator never signs such a pair: its votes rise in view and each *)
(*      justify is at least its lock, which is at least every justify it  *)
(*      voted for before. (Accountable under amnesia_accountable.cfg.)     *)
(*   3. Under the bound, explicit one-vote Byzantine validators change     *)
(*      nothing (Safety under amnesia_safe.cfg).                           *)
(*                                                                         *)
(* Honest behavior, the reductions R1 to R3, blocks and commits are as in *)
(* HotStuff2.tla; tallies count honest power up to a quorum, and a block  *)
(* is certified when honest and Byzantine votes for it reach one.         *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS Honest, Byzantine, Power, MaxView, BlocksPerView

Validators == Honest \cup Byzantine

ASSUME Honest \cap Byzantine = {}
ASSUME Power \in [Validators -> Nat \ {0}]
ASSUME MaxView \in Nat \ {0} /\ BlocksPerView \in Nat \ {0}

RECURSIVE SumPower(_)
SumPower(S) ==
    IF S = {} THEN 0
    ELSE LET v == CHOOSE x \in S : TRUE IN Power[v] + SumPower(S \ {v})

TotalPower == SumPower(Validators)
ByzantinePower == SumPower(Byzantine)
Quorum == TotalPower - (TotalPower - 1) \div 3
ASSUME ByzantinePower < Quorum

Genesis == <<0, 1>>
NoBlock == <<0, 0>>
Ids == {Genesis} \cup ((1..MaxView) \X (1..BlocksPerView))
ViewOf(b) == b[1]

VARIABLES
    parent,         \* parent[b], or NoBlock if b is not proposed
    tally,          \* honest power voted for b, capped at Quorum
    lastVoted,      \* last_voted_view per honest validator
    lockedView,     \* view of locked_qc per honest validator
    byz             \* byz[z][v]: the block z voted for in view v, or NoBlock

vars == <<parent, tally, lastVoted, lockedView, byz>>

Exists(b) == b = Genesis \/ parent[b] # NoBlock
Blocks == {b \in Ids : Exists(b)}
ByzantineFor(b) == {z \in Byzantine : byz[z][ViewOf(b)] = b}
Certified(b) ==
    b = Genesis \/ (Exists(b) /\ tally[b] + SumPower(ByzantineFor(b)) >= Quorum)
CertifiedBlocks == {b \in Blocks : Certified(b)}

Init ==
    /\ parent = [b \in Ids |-> NoBlock]
    /\ tally = [b \in Ids |-> 0]
    /\ lastVoted = [h \in Honest |-> 0]
    /\ lockedView = [h \in Honest |-> 0]
    /\ byz = [z \in Byzantine |-> [v \in 1..MaxView |-> NoBlock]]

CanVote(h, v, jv) == v > lastVoted[h] /\ jv >= lockedView[h]

CastVote(h, b, v, jv) ==
    /\ tally' = [tally EXCEPT ![b] =
                    IF @ + Power[h] >= Quorum THEN Quorum ELSE @ + Power[h]]
    /\ lastVoted' = [lastVoted EXCEPT ![h] = v]
    /\ lockedView' = [lockedView EXCEPT ![h] = jv]

ProposeAndVote(h, v, k, p) ==
    /\ ~Exists(<<v, k>>)
    /\ \A j \in 1..(k - 1) : Exists(<<v, j>>)
    /\ ViewOf(p) < v
    /\ CanVote(h, v, ViewOf(p))
    /\ parent' = [parent EXCEPT ![<<v, k>>] = p]
    /\ CastVote(h, <<v, k>>, v, ViewOf(p))
    /\ UNCHANGED byz

HonestVote(h, b) ==
    /\ CanVote(h, ViewOf(b), ViewOf(parent[b]))
    /\ CastVote(h, b, ViewOf(b), ViewOf(parent[b]))
    /\ UNCHANGED <<parent, byz>>

(* A Byzantine vote: once per view, for any proposed block not yet        *)
(* certified (a later vote changes no certificate, R2), lock ignored.     *)
ByzantineVote(z, b) ==
    /\ byz[z][ViewOf(b)] = NoBlock
    /\ byz' = [byz EXCEPT ![z][ViewOf(b)] = b]
    /\ UNCHANGED <<parent, tally, lastVoted, lockedView>>

Next ==
    LET cert == CertifiedBlocks IN
    \/ \E h \in Honest, v \in 1..MaxView, k \in 1..BlocksPerView, p \in cert :
           ProposeAndVote(h, v, k, p)
    \/ \E h \in Honest, b \in Blocks \ cert : HonestVote(h, b)
    \/ \E z \in Byzantine, b \in (Blocks \ cert) \ {Genesis} : ByzantineVote(z, b)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
RECURSIVE AncestorOrSelf(_, _)
AncestorOrSelf(a, d) ==
    IF a = d THEN TRUE
    ELSE IF ViewOf(d) <= ViewOf(a) THEN FALSE
    ELSE AncestorOrSelf(a, parent[d])

Conflicting(a, b) == ~AncestorOrSelf(a, b) /\ ~AncestorOrSelf(b, a)

DirectlyCommittedIn(cert) ==
    {parent[c] : c \in {x \in cert \ {Genesis} :
                            ViewOf(x) = ViewOf(parent[x]) + 1}}

CommittedBlocks ==
    LET direct == DirectlyCommittedIn(CertifiedBlocks)
    IN {b \in Blocks : \E d \in direct : AncestorOrSelf(b, d)}

Safety ==
    LET committed == CommittedBlocks
    IN \A a, b \in committed : ~Conflicting(a, b)

(* No same-slot conflict, by construction: one Byzantine vote per view,   *)
(* and with BlocksPerView = 1 one proposal per view.                       *)

(* A lock violation provable from two signed votes and the two blocks'    *)
(* headers (each header names its justify's view).                         *)
LockViolation(z) ==
    \E v1, v2 \in 1..MaxView :
        /\ v1 < v2
        /\ byz[z][v1] # NoBlock
        /\ byz[z][v2] # NoBlock
        /\ ViewOf(parent[byz[z][v2]]) < ViewOf(parent[byz[z][v1]])

Culprits == {z \in Byzantine : LockViolation(z)}

(* Accountable safety: a fork leaves at least a third of the power        *)
(* provably culpable.                                                      *)
Accountable == Safety \/ 3 * SumPower(Culprits) >= TotalPower

(* Soundness of the evidence: it can only name Byzantine validators, by   *)
(* construction; honest votes are not recorded per view, and the honest  *)
(* argument is in the header comment.                                     *)
=============================================================================
